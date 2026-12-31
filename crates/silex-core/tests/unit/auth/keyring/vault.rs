use std::collections::HashMap;
use std::sync::RwLock;

use super::*;

impl OsKeyringVault {
    fn with_backend(
        service_name: impl Into<String>,
        max_chunk_bytes: usize,
        backend: Arc<dyn KeyringBackend>,
    ) -> Self {
        Self {
            service_name: service_name.into(),
            max_chunk_bytes: max_chunk_bytes.max(1),
            backend,
        }
    }
}

/// 单次写入故障注入规则。
struct FailSetRule {
    needle: String,
    skip_remaining: usize,
}

/// 模拟具备单条字节上限、不可用开关与确定性故障注入的 Keyring 后端。
struct MockKeyringBackend {
    max_blob_bytes: usize,
    unavailable: bool,
    entries: RwLock<HashMap<(String, String), Vec<u8>>>,
    fail_rule: RwLock<Option<FailSetRule>>,
}

impl MockKeyringBackend {
    fn new(max_blob_bytes: usize) -> Self {
        Self {
            max_blob_bytes,
            unavailable: false,
            entries: RwLock::new(HashMap::new()),
            fail_rule: RwLock::new(None),
        }
    }

    fn unavailable() -> Self {
        Self {
            max_blob_bytes: 2560,
            unavailable: true,
            entries: RwLock::new(HashMap::new()),
            fail_rule: RwLock::new(None),
        }
    }

    fn entry_count(&self) -> usize {
        self.entries.read().map(|guard| guard.len()).unwrap_or(0)
    }

    fn insert_raw_key(&self, service: &str, key: &str, value: &[u8]) {
        if let Ok(mut guard) = self.entries.write() {
            guard.insert((service.to_owned(), key.to_owned()), value.to_vec());
        }
    }

    fn get_raw_key(&self, service: &str, key: &str) -> Option<Vec<u8>> {
        self.entries
            .read()
            .ok()
            .and_then(|guard| guard.get(&(service.to_owned(), key.to_owned())).cloned())
    }

    fn contains_raw_key(&self, service: &str, key: &str) -> bool {
        self.entries
            .read()
            .map(|guard| guard.contains_key(&(service.to_owned(), key.to_owned())))
            .unwrap_or(false)
    }

    fn remove_raw_key(&self, service: &str, key: &str) {
        if let Ok(mut guard) = self.entries.write() {
            guard.remove(&(service.to_owned(), key.to_owned()));
        }
    }

    fn fail_next_set_containing(&self, needle: &str, skip: usize) {
        if let Ok(mut guard) = self.fail_rule.write() {
            *guard = Some(FailSetRule {
                needle: needle.to_owned(),
                skip_remaining: skip,
            });
        }
    }

    fn should_inject_set_failure(&self, key: &str) -> bool {
        let Ok(mut guard) = self.fail_rule.write() else {
            return false;
        };
        let Some(rule) = guard.as_mut() else {
            return false;
        };
        if !key.contains(&rule.needle) {
            return false;
        }
        if rule.skip_remaining > 0 {
            rule.skip_remaining -= 1;
            return false;
        }
        *guard = None;
        true
    }
}

impl KeyringBackend for MockKeyringBackend {
    fn check_availability(&self) -> Result<()> {
        if self.unavailable {
            return Err(CoreError::KeyringUnavailable {
                detail: "mock keyring service offline".to_owned(),
            });
        }
        Ok(())
    }

    fn set_secret(&self, service: &str, key: &str, secret: &[u8]) -> Result<()> {
        if self.unavailable {
            return Err(CoreError::KeyringUnavailable {
                detail: "mock keyring service offline".to_owned(),
            });
        }
        if self.should_inject_set_failure(key) {
            return Err(CoreError::Vault {
                kind: VaultErrorKind::Write,
                detail: format!("injected write failure on key '{key}'"),
            });
        }
        if secret.len() > self.max_blob_bytes {
            return Err(CoreError::Vault {
                kind: VaultErrorKind::Write,
                detail: format!(
                    "blob size {} exceeds mock platform limit {}",
                    secret.len(),
                    self.max_blob_bytes
                ),
            });
        }
        let mut guard = self.entries.write().map_err(|_| CoreError::Vault {
            kind: VaultErrorKind::Write,
            detail: "mock keyring lock poisoned".to_owned(),
        })?;
        guard.insert((service.to_owned(), key.to_owned()), secret.to_vec());
        Ok(())
    }

    fn get_secret(&self, service: &str, key: &str) -> Result<Option<Vec<u8>>> {
        if self.unavailable {
            return Err(CoreError::KeyringUnavailable {
                detail: "mock keyring service offline".to_owned(),
            });
        }
        let guard = self.entries.read().map_err(|_| CoreError::Vault {
            kind: VaultErrorKind::Read,
            detail: "mock keyring lock poisoned".to_owned(),
        })?;
        Ok(guard.get(&(service.to_owned(), key.to_owned())).cloned())
    }

    fn delete_secret(&self, service: &str, key: &str) -> Result<()> {
        if self.unavailable {
            return Err(CoreError::KeyringUnavailable {
                detail: "mock keyring service offline".to_owned(),
            });
        }
        let mut guard = self.entries.write().map_err(|_| CoreError::Vault {
            kind: VaultErrorKind::Delete,
            detail: "mock keyring lock poisoned".to_owned(),
        })?;
        guard.remove(&(service.to_owned(), key.to_owned()));
        Ok(())
    }
}

#[test]
fn chunked_roundtrip_handles_tokens_above_windows_2560_byte_limit() -> Result<()> {
    let backend = Arc::new(MockKeyringBackend::new(2560));
    let vault = OsKeyringVault::with_backend(
        KEYRING_SERVICE_NAME,
        DEFAULT_MAX_CHUNK_BYTES,
        Arc::<MockKeyringBackend>::clone(&backend),
    );
    let record_id = Uuid::new_v4();

    // 构造远超 2560 字节上限的长令牌（包含多字节 UTF-8 字符验证跨分片拼接）
    let long_access = format!("eyJ{}.{}", "A".repeat(3100), "中".repeat(400));
    let long_refresh = format!("M.R3_BAY.{}", "B".repeat(2900));
    let client_token = "client-token-short";

    let secrets = StoredSecrets {
        access_token: Some(SecretToken::new(long_access.clone())),
        refresh_token: Some(SecretToken::new(long_refresh.clone())),
        client_token: Some(SecretToken::new(client_token)),
    };

    vault.store(record_id, &secrets)?;
    assert!(backend.entry_count() > 6);

    let loaded = vault.load(record_id)?.ok_or_else(|| CoreError::Vault {
        kind: VaultErrorKind::Read,
        detail: "expected stored secrets".to_owned(),
    })?;
    assert_eq!(
        loaded.access_token.as_ref().map(SecretToken::expose_secret),
        Some(long_access.as_str())
    );
    assert_eq!(
        loaded
            .refresh_token
            .as_ref()
            .map(SecretToken::expose_secret),
        Some(long_refresh.as_str())
    );
    assert_eq!(
        loaded.client_token.as_ref().map(SecretToken::expose_secret),
        Some(client_token)
    );

    // 覆写为更短的令牌并移除 refresh_token，验证历史多余分片被彻底清理
    let updated = StoredSecrets {
        access_token: Some(SecretToken::new("short-access")),
        refresh_token: None,
        client_token: None,
    };
    vault.store(record_id, &updated)?;
    // 仅剩 access_token 的 meta + 1 个 chunk = 2 条记录
    assert_eq!(backend.entry_count(), 2);

    let reloaded = vault.load(record_id)?.ok_or_else(|| CoreError::Vault {
        kind: VaultErrorKind::Read,
        detail: "expected updated secrets".to_owned(),
    })?;
    assert_eq!(
        reloaded
            .access_token
            .as_ref()
            .map(SecretToken::expose_secret),
        Some("short-access")
    );
    assert!(reloaded.refresh_token.is_none());
    assert!(reloaded.client_token.is_none());

    // 删除账号后底层 Keyring 零残留
    vault.delete(record_id)?;
    assert_eq!(backend.entry_count(), 0);
    assert!(vault.load(record_id)?.is_none());
    Ok(())
}

#[test]
fn load_missing_returns_none_and_unavailable_propagates_error() -> Result<()> {
    let missing_vault = OsKeyringVault::with_backend(
        KEYRING_SERVICE_NAME,
        DEFAULT_MAX_CHUNK_BYTES,
        Arc::new(MockKeyringBackend::new(2560)),
    );
    missing_vault.check_availability()?;
    assert!(missing_vault.load(Uuid::new_v4())?.is_none());

    let unavailable_vault = OsKeyringVault::with_backend(
        KEYRING_SERVICE_NAME,
        DEFAULT_MAX_CHUNK_BYTES,
        Arc::new(MockKeyringBackend::unavailable()),
    );
    assert!(matches!(
        unavailable_vault.check_availability(),
        Err(CoreError::KeyringUnavailable { .. })
    ));
    let err = unavailable_vault.load(Uuid::new_v4());
    assert!(matches!(err, Err(CoreError::KeyringUnavailable { .. })));
    Ok(())
}

#[test]
fn missing_chunk_returns_vault_error_without_leaking_secret() -> Result<()> {
    let backend = Arc::new(MockKeyringBackend::new(2560));
    let vault = OsKeyringVault::with_backend(
        KEYRING_SERVICE_NAME,
        16,
        Arc::<MockKeyringBackend>::clone(&backend),
    );
    let record_id = Uuid::new_v4();
    let secret_marker = "TOP_SECRET_TOKEN_VALUE_1234567890_ABCDEF";

    vault.store(
        record_id,
        &StoredSecrets {
            access_token: Some(SecretToken::new(secret_marker)),
            refresh_token: None,
            client_token: None,
        },
    )?;

    let meta_bytes = backend
        .get_raw_key(
            KEYRING_SERVICE_NAME,
            &SecretField::Access.meta_key(record_id),
        )
        .ok_or_else(|| CoreError::Vault {
            kind: VaultErrorKind::Read,
            detail: "expected access meta key".to_owned(),
        })?;
    let meta = parse_chunk_meta(&meta_bytes, SecretField::Access)?;
    assert!(matches!(meta, ChunkMeta::V2 { .. }));

    backend.remove_raw_key(
        KEYRING_SERVICE_NAME,
        &meta.chunk_key(record_id, SecretField::Access, 1),
    );

    let err = vault.load(record_id);
    match err {
        Err(CoreError::Vault {
            kind: VaultErrorKind::Corrupted,
            detail,
        }) => {
            assert!(!detail.contains(secret_marker));
            assert!(detail.contains("missing chunk 1"));
        }
        other => {
            return Err(CoreError::Vault {
                kind: VaultErrorKind::Corrupted,
                detail: format!("expected Vault Corrupted error, got {other:?}"),
            });
        }
    }
    Ok(())
}

#[test]
fn v2_chunk_write_failure_rolls_back_new_chunks_and_preserves_old_secrets() -> Result<()> {
    let backend = Arc::new(MockKeyringBackend::new(2560));
    let vault = OsKeyringVault::with_backend(
        KEYRING_SERVICE_NAME,
        16,
        Arc::<MockKeyringBackend>::clone(&backend),
    );
    let record_id = Uuid::new_v4();

    let old_secrets = StoredSecrets {
        access_token: Some(SecretToken::new("OLD_ACCESS_TOKEN_1234567890_ABCDEF")),
        refresh_token: Some(SecretToken::new("OLD_REFRESH_TOKEN_1234567890")),
        client_token: None,
    };
    vault.store(record_id, &old_secrets)?;
    let stable_count = backend.entry_count();

    // 模拟写入新分代 access_token 第 2 个分片时失败
    backend.fail_next_set_containing(":access_token:gen:", 1);
    let new_secrets = StoredSecrets {
        access_token: Some(SecretToken::new("NEW_ACCESS_TOKEN_9999999999_ZYXWVU")),
        refresh_token: Some(SecretToken::new("NEW_REFRESH_TOKEN_9999999999")),
        client_token: None,
    };
    let err = vault.store(record_id, &new_secrets);
    assert!(matches!(err, Err(CoreError::Vault { .. })));

    // 临时新分代分片已被清理，旧凭据完整无损
    assert_eq!(backend.entry_count(), stable_count);
    let loaded = vault.load(record_id)?.ok_or_else(|| CoreError::Vault {
        kind: VaultErrorKind::Read,
        detail: "expected preserved old secrets".to_owned(),
    })?;
    assert_eq!(
        loaded.access_token.as_ref().map(SecretToken::expose_secret),
        Some("OLD_ACCESS_TOKEN_1234567890_ABCDEF")
    );
    assert_eq!(
        loaded
            .refresh_token
            .as_ref()
            .map(SecretToken::expose_secret),
        Some("OLD_REFRESH_TOKEN_1234567890")
    );
    Ok(())
}

#[test]
fn v2_meta_commit_failure_rolls_back_previous_meta_and_new_chunks() -> Result<()> {
    let backend = Arc::new(MockKeyringBackend::new(2560));
    let vault = OsKeyringVault::with_backend(
        KEYRING_SERVICE_NAME,
        16,
        Arc::<MockKeyringBackend>::clone(&backend),
    );
    let record_id = Uuid::new_v4();

    let old_secrets = StoredSecrets {
        access_token: Some(SecretToken::new("OLD_ACCESS_META_TEST_1234567890")),
        refresh_token: Some(SecretToken::new("OLD_REFRESH_META_TEST_1234567890")),
        client_token: None,
    };
    vault.store(record_id, &old_secrets)?;
    let stable_count = backend.entry_count();

    // 第 1 个字段 meta 已切换后，第 2 个字段 refresh_token:meta 写入失败
    backend.fail_next_set_containing(":refresh_token:meta", 0);
    let new_secrets = StoredSecrets {
        access_token: Some(SecretToken::new("NEW_ACCESS_META_TEST_0987654321")),
        refresh_token: Some(SecretToken::new("NEW_REFRESH_META_TEST_0987654321")),
        client_token: Some(SecretToken::new("NEW_CLIENT_META_TEST")),
    };
    let err = vault.store(record_id, &new_secrets);
    assert!(matches!(err, Err(CoreError::Vault { .. })));

    // 第 1 个字段 meta 已回滚为旧值，全部新分代 chunk 已被清理
    assert_eq!(backend.entry_count(), stable_count);
    let loaded = vault.load(record_id)?.ok_or_else(|| CoreError::Vault {
        kind: VaultErrorKind::Read,
        detail: "expected rolled back secrets".to_owned(),
    })?;
    assert_eq!(
        loaded.access_token.as_ref().map(SecretToken::expose_secret),
        Some("OLD_ACCESS_META_TEST_1234567890")
    );
    assert_eq!(
        loaded
            .refresh_token
            .as_ref()
            .map(SecretToken::expose_secret),
        Some("OLD_REFRESH_META_TEST_1234567890")
    );
    assert!(loaded.client_token.is_none());

    // 全新记录在提交第 2 个字段失败时，第 1 个字段新建的 meta 也会被删除
    let fresh_id = Uuid::new_v4();
    backend.fail_next_set_containing(":refresh_token:meta", 0);
    let err2 = vault.store(fresh_id, &new_secrets);
    assert!(matches!(err2, Err(CoreError::Vault { .. })));
    assert_eq!(backend.entry_count(), stable_count);
    assert!(vault.load(fresh_id)?.is_none());
    Ok(())
}

#[test]
fn legacy_v1_metadata_is_readable_and_upgraded_to_v2_on_store() -> Result<()> {
    let backend = Arc::new(MockKeyringBackend::new(2560));
    let vault = OsKeyringVault::with_backend(
        KEYRING_SERVICE_NAME,
        16,
        Arc::<MockKeyringBackend>::clone(&backend),
    );
    let record_id = Uuid::new_v4();

    let v1_meta_key = SecretField::Access.meta_key(record_id);
    let v1_chunk0 = SecretField::Access.v1_chunk_key(record_id, 0);
    let v1_chunk1 = SecretField::Access.v1_chunk_key(record_id, 1);

    backend.insert_raw_key(KEYRING_SERVICE_NAME, &v1_meta_key, b"v1:2");
    backend.insert_raw_key(KEYRING_SERVICE_NAME, &v1_chunk0, b"LEGACY_V1_PART1_");
    backend.insert_raw_key(KEYRING_SERVICE_NAME, &v1_chunk1, b"LEGACY_V1_PART2");

    let loaded = vault.load(record_id)?.ok_or_else(|| CoreError::Vault {
        kind: VaultErrorKind::Read,
        detail: "expected legacy v1 secret".to_owned(),
    })?;
    assert_eq!(
        loaded.access_token.as_ref().map(SecretToken::expose_secret),
        Some("LEGACY_V1_PART1_LEGACY_V1_PART2")
    );

    // 再次写入后应自动升级为 v2 并清理旧 v1 分片
    vault.store(
        record_id,
        &StoredSecrets {
            access_token: Some(SecretToken::new("UPGRADED_V2")),
            refresh_token: None,
            client_token: None,
        },
    )?;

    let new_meta_bytes = backend
        .get_raw_key(KEYRING_SERVICE_NAME, &v1_meta_key)
        .ok_or_else(|| CoreError::Vault {
            kind: VaultErrorKind::Read,
            detail: "expected upgraded meta key".to_owned(),
        })?;
    let new_meta = parse_chunk_meta(&new_meta_bytes, SecretField::Access)?;
    assert!(matches!(new_meta, ChunkMeta::V2 { count: 1, .. }));
    assert!(!backend.contains_raw_key(KEYRING_SERVICE_NAME, &v1_chunk0));
    assert!(!backend.contains_raw_key(KEYRING_SERVICE_NAME, &v1_chunk1));
    assert_eq!(backend.entry_count(), 2);

    let reloaded = vault.load(record_id)?.ok_or_else(|| CoreError::Vault {
        kind: VaultErrorKind::Read,
        detail: "expected upgraded v2 secret".to_owned(),
    })?;
    assert_eq!(
        reloaded
            .access_token
            .as_ref()
            .map(SecretToken::expose_secret),
        Some("UPGRADED_V2")
    );
    Ok(())
}

#[test]
#[ignore = "需要访问本机真实操作系统凭据库（手工联调运行）"]
fn real_os_keyring_roundtrip_and_cleanup() -> Result<()> {
    let vault = OsKeyringVault::new();
    vault.check_availability()?;

    let record_id = Uuid::new_v4();
    let long_token = format!("silex-test-{}", "X".repeat(3000));
    let secrets = StoredSecrets {
        access_token: Some(SecretToken::new(long_token.clone())),
        refresh_token: Some(SecretToken::new("silex-refresh-test")),
        client_token: None,
    };

    vault.store(record_id, &secrets)?;
    let loaded = vault.load(record_id)?.ok_or_else(|| CoreError::Vault {
        kind: VaultErrorKind::Read,
        detail: "expected real os keyring secrets".to_owned(),
    })?;
    assert_eq!(
        loaded.access_token.as_ref().map(SecretToken::expose_secret),
        Some(long_token.as_str())
    );

    vault.delete(record_id)?;
    assert!(vault.load(record_id)?.is_none());
    Ok(())
}
