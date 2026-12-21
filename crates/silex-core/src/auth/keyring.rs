//! 操作系统原生凭据库（OS Keyring）后端实现。
//!
//! 严格遵循 v0.1 安全红线：
//! - 仅使用操作系统原生凭据服务（Windows 凭据管理器 / macOS Keychain / Linux Secret Service），
//!   严禁回退到任何明文磁盘文件；
//! - 针对 Windows Credential Manager 单条 `CredentialBlob` 的 2560 字节硬上限，
//!   将 `access_token`、`refresh_token`、`client_token` 按字段独立分键并按定长分片存储；
//! - 覆写或删除账号凭据时自动清理全部历史分片与元数据条目，防止孤儿凭据残留。

use std::sync::Arc;

use mc_authkit::SecretToken;
use uuid::Uuid;

use super::model::{KEYRING_SERVICE_NAME, StoredSecrets};
use super::vault::CredentialVault;
use crate::error::{CoreError, Result};

/// 单个 Keyring 条目的默认最大分片字节数。
///
/// Windows 凭据管理器单条 `CredentialBlob` 硬上限为 2560 字节；
/// 取 1024 字节可在各平台保留充足安全余量（即使底层出现编码开销也不会触碰上限）。
pub const DEFAULT_MAX_CHUNK_BYTES: usize = 1024;

/// 分片元数据版本号前缀。
const META_PREFIX: &str = "v1:";

/// 单个字段最大允许分片数上限（防止元数据损坏时出现异常循环读取）。
const MAX_CHUNKS_PER_FIELD: usize = 256;

/// 分键存储的敏感令牌字段标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SecretField {
    Access,
    Refresh,
    Client,
}

impl SecretField {
    const ALL: [Self; 3] = [Self::Access, Self::Refresh, Self::Client];

    const fn as_str(self) -> &'static str {
        match self {
            Self::Access => "access_token",
            Self::Refresh => "refresh_token",
            Self::Client => "client_token",
        }
    }

    fn meta_key(self, record_id: Uuid) -> String {
        format!("{record_id}:{}:meta", self.as_str())
    }

    fn chunk_key(self, record_id: Uuid, index: usize) -> String {
        format!("{record_id}:{}:{index}", self.as_str())
    }
}

/// 底层 Keyring 读写抽象，用于隔离原生 OS 后端与确定性单元测试替身。
trait KeyringBackend: Send + Sync {
    /// 写入原始字节凭据。
    fn set_secret(&self, service: &str, key: &str, secret: &[u8]) -> Result<()>;

    /// 读取原始字节凭据；条目不存在时返回 `Ok(None)`。
    fn get_secret(&self, service: &str, key: &str) -> Result<Option<Vec<u8>>>;

    /// 删除指定键对应的凭据；条目不存在时应视为幂等成功。
    fn delete_secret(&self, service: &str, key: &str) -> Result<()>;
}

/// 基于 `keyring` crate 的操作系统原生凭据库后端。
#[derive(Debug, Default)]
struct NativeKeyringBackend;

impl KeyringBackend for NativeKeyringBackend {
    fn set_secret(&self, service: &str, key: &str, secret: &[u8]) -> Result<()> {
        let entry = open_native_entry(service, key)?;
        entry.set_secret(secret).map_err(map_keyring_error)
    }

    fn get_secret(&self, service: &str, key: &str) -> Result<Option<Vec<u8>>> {
        let entry = open_native_entry(service, key)?;
        match entry.get_secret() {
            Ok(bytes) => Ok(Some(bytes)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(map_keyring_error(err)),
        }
    }

    fn delete_secret(&self, service: &str, key: &str) -> Result<()> {
        let entry = open_native_entry(service, key)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(map_keyring_error(err)),
        }
    }
}

/// 创建原生 Keyring 条目句柄，并将初始化失败统一映射为 [`CoreError::KeyringUnavailable`]。
fn open_native_entry(service: &str, key: &str) -> Result<keyring::Entry> {
    if let Err(init_err) = keyring::Entry::store_status() {
        return Err(CoreError::KeyringUnavailable {
            detail: sanitize_keyring_error(init_err),
        });
    }
    keyring::Entry::new(service, key).map_err(map_keyring_error)
}

/// 将 `keyring::Error` 精确映射为 `CoreError`，严格避免暴露任何敏感凭据字节。
fn map_keyring_error(err: keyring::Error) -> CoreError {
    match err {
        keyring::Error::NoStorageAccess(_)
        | keyring::Error::NoDefaultStore
        | keyring::Error::PlatformFailure(_)
        | keyring::Error::NotSupportedByStore(_) => CoreError::KeyringUnavailable {
            detail: sanitize_keyring_error(&err),
        },
        keyring::Error::BadEncoding(_) => CoreError::Vault {
            detail: "keyring entry payload has invalid encoding".to_owned(),
        },
        keyring::Error::BadDataFormat(_, _) => CoreError::Vault {
            detail: "keyring entry payload has invalid format".to_owned(),
        },
        keyring::Error::TooLong(attr, limit) => CoreError::Vault {
            detail: format!("keyring attribute '{attr}' exceeded platform limit of {limit}"),
        },
        keyring::Error::Invalid(attr, reason) => CoreError::Vault {
            detail: format!("invalid keyring attribute '{attr}': {reason}"),
        },
        keyring::Error::Ambiguous(items) => CoreError::Vault {
            detail: format!("ambiguous keyring lookup matched {} entries", items.len()),
        },
        keyring::Error::BadStoreFormat(reason) => CoreError::Vault {
            detail: format!("keyring store format error: {reason}"),
        },
        keyring::Error::NoEntry => CoreError::Vault {
            detail: "unexpected missing keyring entry".to_owned(),
        },
        other => CoreError::Vault {
            detail: sanitize_keyring_error(&other),
        },
    }
}

/// 提取安全的错误摘要，避免在错误消息中打印原始凭据内容。
fn sanitize_keyring_error(err: &keyring::Error) -> String {
    match err {
        keyring::Error::BadEncoding(_) | keyring::Error::BadDataFormat(_, _) => {
            "malformed keyring payload".to_owned()
        }
        other => other.to_string(),
    }
}

/// 基于操作系统原生凭据服务的 [`CredentialVault`] 实现。
///
/// 使用固定服务名 [`KEYRING_SERVICE_NAME`]（`org.silexmc.SilexLauncher`），
/// 并通过“分字段 + 定长分片”机制规避 Windows 凭据管理器 2560 字节单条上限。
#[derive(Clone)]
pub struct OsKeyringVault {
    service_name: String,
    max_chunk_bytes: usize,
    backend: Arc<dyn KeyringBackend>,
}

impl std::fmt::Debug for OsKeyringVault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OsKeyringVault")
            .field("service_name", &self.service_name)
            .field("max_chunk_bytes", &self.max_chunk_bytes)
            .finish()
    }
}

impl Default for OsKeyringVault {
    fn default() -> Self {
        Self::new()
    }
}

impl OsKeyringVault {
    /// 使用默认服务名与默认分片大小创建 OS Keyring 凭据库实例。
    #[must_use]
    pub fn new() -> Self {
        Self {
            service_name: KEYRING_SERVICE_NAME.to_owned(),
            max_chunk_bytes: DEFAULT_MAX_CHUNK_BYTES,
            backend: Arc::new(NativeKeyringBackend),
        }
    }

    /// 检查当前运行环境的操作系统凭据服务是否已初始化可用。
    pub fn check_availability(&self) -> Result<()> {
        if let Err(err) = keyring::Entry::store_status() {
            return Err(CoreError::KeyringUnavailable {
                detail: sanitize_keyring_error(err),
            });
        }
        Ok(())
    }

    /// 返回当前使用的 Keyring 服务标识名。
    #[must_use]
    pub fn service_name(&self) -> &str {
        &self.service_name
    }

    /// 写入或清空单个令牌字段，并自动清理不再使用的历史分片。
    fn store_field(
        &self,
        record_id: Uuid,
        field: SecretField,
        token: Option<&SecretToken>,
    ) -> Result<()> {
        let old_count = self.read_chunk_count_lenient(record_id, field)?;
        let meta_key = field.meta_key(record_id);

        match token {
            Some(secret) => {
                let bytes = secret.expose_secret().as_bytes();
                let chunks: Vec<&[u8]> = if bytes.is_empty() {
                    Vec::new()
                } else {
                    bytes.chunks(self.max_chunk_bytes).collect()
                };

                if chunks.len() > MAX_CHUNKS_PER_FIELD {
                    return Err(CoreError::Vault {
                        detail: format!(
                            "secret field '{}' exceeded maximum chunk limit ({})",
                            field.as_str(),
                            MAX_CHUNKS_PER_FIELD
                        ),
                    });
                }

                for (index, chunk) in chunks.iter().enumerate() {
                    let chunk_key = field.chunk_key(record_id, index);
                    self.backend
                        .set_secret(&self.service_name, &chunk_key, chunk)?;
                }

                let meta_value = format!("{META_PREFIX}{}", chunks.len());
                self.backend
                    .set_secret(&self.service_name, &meta_key, meta_value.as_bytes())?;

                for stale_index in chunks.len()..old_count {
                    let stale_key = field.chunk_key(record_id, stale_index);
                    self.backend.delete_secret(&self.service_name, &stale_key)?;
                }
            }
            None => {
                self.backend.delete_secret(&self.service_name, &meta_key)?;
                for index in 0..old_count {
                    let chunk_key = field.chunk_key(record_id, index);
                    self.backend.delete_secret(&self.service_name, &chunk_key)?;
                }
            }
        }

        Ok(())
    }

    /// 读取并重组单个令牌字段的分片；条目不存在时返回 `Ok(None)`。
    fn load_field(&self, record_id: Uuid, field: SecretField) -> Result<Option<SecretToken>> {
        let meta_key = field.meta_key(record_id);
        let Some(meta_bytes) = self.backend.get_secret(&self.service_name, &meta_key)? else {
            return Ok(None);
        };

        let chunk_count = parse_chunk_meta(&meta_bytes, field)?;
        if chunk_count == 0 {
            return Ok(Some(SecretToken::new(String::new())));
        }

        let mut assembled = Vec::with_capacity(chunk_count.saturating_mul(self.max_chunk_bytes));
        for index in 0..chunk_count {
            let chunk_key = field.chunk_key(record_id, index);
            let Some(chunk) = self.backend.get_secret(&self.service_name, &chunk_key)? else {
                return Err(CoreError::Vault {
                    detail: format!(
                        "missing chunk {index} of {chunk_count} for secret field '{}'",
                        field.as_str()
                    ),
                });
            };
            assembled.extend_from_slice(&chunk);
        }

        let text = String::from_utf8(assembled).map_err(|_| CoreError::Vault {
            detail: format!(
                "assembled secret field '{}' is not valid UTF-8",
                field.as_str()
            ),
        })?;
        Ok(Some(SecretToken::new(text)))
    }

    /// 删除单个令牌字段的元数据与全部分片。
    fn delete_field(&self, record_id: Uuid, field: SecretField) -> Result<()> {
        let old_count = self.read_chunk_count_lenient(record_id, field)?;
        let meta_key = field.meta_key(record_id);

        for index in 0..old_count {
            let chunk_key = field.chunk_key(record_id, index);
            self.backend.delete_secret(&self.service_name, &chunk_key)?;
        }
        self.backend.delete_secret(&self.service_name, &meta_key)?;
        Ok(())
    }

    /// 读取已有分片数量用于清理旧数据；若元数据缺失或损坏则返回 0，但透传底层不可用错误。
    fn read_chunk_count_lenient(&self, record_id: Uuid, field: SecretField) -> Result<usize> {
        let meta_key = field.meta_key(record_id);
        let Some(meta_bytes) = self.backend.get_secret(&self.service_name, &meta_key)? else {
            return Ok(0);
        };
        Ok(parse_chunk_meta(&meta_bytes, field).unwrap_or(0))
    }
}

impl CredentialVault for OsKeyringVault {
    fn store(&self, record_id: Uuid, secrets: &StoredSecrets) -> Result<()> {
        self.store_field(
            record_id,
            SecretField::Access,
            secrets.access_token.as_ref(),
        )?;
        self.store_field(
            record_id,
            SecretField::Refresh,
            secrets.refresh_token.as_ref(),
        )?;
        self.store_field(
            record_id,
            SecretField::Client,
            secrets.client_token.as_ref(),
        )?;
        Ok(())
    }

    fn load(&self, record_id: Uuid) -> Result<Option<StoredSecrets>> {
        let access_token = self.load_field(record_id, SecretField::Access)?;
        let refresh_token = self.load_field(record_id, SecretField::Refresh)?;
        let client_token = self.load_field(record_id, SecretField::Client)?;

        let secrets = StoredSecrets {
            access_token,
            refresh_token,
            client_token,
        };
        if secrets.is_empty() {
            Ok(None)
        } else {
            Ok(Some(secrets))
        }
    }

    fn delete(&self, record_id: Uuid) -> Result<()> {
        for field in SecretField::ALL {
            self.delete_field(record_id, field)?;
        }
        Ok(())
    }
}

/// 解析分片元数据内容（格式：`v1:<count>`）。
fn parse_chunk_meta(bytes: &[u8], field: SecretField) -> Result<usize> {
    let text = std::str::from_utf8(bytes).map_err(|_| CoreError::Vault {
        detail: format!("corrupted chunk metadata for field '{}'", field.as_str()),
    })?;
    let Some(count_str) = text.strip_prefix(META_PREFIX) else {
        return Err(CoreError::Vault {
            detail: format!(
                "unsupported chunk metadata format for field '{}'",
                field.as_str()
            ),
        });
    };
    let count = count_str.parse::<usize>().map_err(|_| CoreError::Vault {
        detail: format!(
            "invalid chunk count in metadata for field '{}'",
            field.as_str()
        ),
    })?;
    if count > MAX_CHUNKS_PER_FIELD {
        return Err(CoreError::Vault {
            detail: format!(
                "chunk count {count} exceeds safety limit for field '{}'",
                field.as_str()
            ),
        });
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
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

    /// 模拟具备单条字节上限与不可用开关的 Keyring 后端。
    struct MockKeyringBackend {
        max_blob_bytes: usize,
        unavailable: bool,
        entries: RwLock<HashMap<(String, String), Vec<u8>>>,
    }

    impl MockKeyringBackend {
        fn new(max_blob_bytes: usize) -> Self {
            Self {
                max_blob_bytes,
                unavailable: false,
                entries: RwLock::new(HashMap::new()),
            }
        }

        fn unavailable() -> Self {
            Self {
                max_blob_bytes: 2560,
                unavailable: true,
                entries: RwLock::new(HashMap::new()),
            }
        }

        fn entry_count(&self) -> usize {
            self.entries.read().map(|guard| guard.len()).unwrap_or(0)
        }

        fn remove_raw_key(&self, service: &str, key: &str) {
            if let Ok(mut guard) = self.entries.write() {
                guard.remove(&(service.to_owned(), key.to_owned()));
            }
        }
    }

    impl KeyringBackend for MockKeyringBackend {
        fn set_secret(&self, service: &str, key: &str, secret: &[u8]) -> Result<()> {
            if self.unavailable {
                return Err(CoreError::KeyringUnavailable {
                    detail: "mock keyring service offline".to_owned(),
                });
            }
            if secret.len() > self.max_blob_bytes {
                return Err(CoreError::Vault {
                    detail: format!(
                        "blob size {} exceeds mock platform limit {}",
                        secret.len(),
                        self.max_blob_bytes
                    ),
                });
            }
            let mut guard = self.entries.write().map_err(|_| CoreError::Vault {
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
            backend.clone(),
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
        assert!(missing_vault.load(Uuid::new_v4())?.is_none());

        let unavailable_vault = OsKeyringVault::with_backend(
            KEYRING_SERVICE_NAME,
            DEFAULT_MAX_CHUNK_BYTES,
            Arc::new(MockKeyringBackend::unavailable()),
        );
        let err = unavailable_vault.load(Uuid::new_v4());
        assert!(matches!(err, Err(CoreError::KeyringUnavailable { .. })));
        Ok(())
    }

    #[test]
    fn missing_chunk_returns_vault_error_without_leaking_secret() -> Result<()> {
        let backend = Arc::new(MockKeyringBackend::new(2560));
        let vault = OsKeyringVault::with_backend(KEYRING_SERVICE_NAME, 16, backend.clone());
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

        backend.remove_raw_key(
            KEYRING_SERVICE_NAME,
            &SecretField::Access.chunk_key(record_id, 1),
        );

        let err = vault.load(record_id);
        match err {
            Err(CoreError::Vault { detail }) => {
                assert!(!detail.contains(secret_marker));
                assert!(detail.contains("missing chunk 1"));
            }
            other => {
                return Err(CoreError::Vault {
                    detail: format!("expected Vault error, got {other:?}"),
                });
            }
        }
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
}
