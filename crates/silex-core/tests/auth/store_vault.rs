//! `auth::store` 与 `auth::vault` 模块单元测试。

use std::fs;
use std::path::{Path, PathBuf};

use mc_authkit::SecretToken;
use silex_core::auth::{
    AccountKind, AccountLoadStatus, AccountStore, AccountSummary, AccountsIndex, CredentialVault,
    InMemoryVault, StoredSecrets,
};
use silex_core::config::LauncherPaths;
use silex_core::error::{CoreError, Result};
use uuid::Uuid;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("silex-{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).map_err(|source| CoreError::Io {
            path: dir.clone(),
            source,
        })?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn accounts_store_roundtrip_and_rejects_forbidden_secret_fields() -> Result<()> {
    let guard = TempDirGuard::new("accounts-store")?;
    let paths = LauncherPaths::from_root(guard.path());
    let store = AccountStore::from_paths(&paths);

    let initial = store.load()?;
    assert_eq!(initial.status, AccountLoadStatus::CreatedDefault);
    assert!(initial.index.accounts.is_empty());

    let record_id = Uuid::new_v4();
    let index = AccountsIndex {
        active_account_id: Some(record_id),
        accounts: vec![AccountSummary {
            record_id,
            username: "Steve".to_owned(),
            profile_uuid: Uuid::new_v4(),
            kind: AccountKind::Offline,
            skin_url: None,
            token_expires_at: None,
            offline_skin_id: None,
            offline_skin_variant: None,
        }],
    };

    store.save(&index)?;
    let loaded = store.load()?;
    assert_eq!(loaded.status, AccountLoadStatus::Loaded);
    assert_eq!(loaded.index, index);

    // 含敏感令牌字段的 TOML 必须被拒绝
    let forbidden = r#"
[[accounts]]
record_id = "550e8400-e29b-41d4-a716-446655440000"
username = "Leaky"
profile_uuid = "5627dd98-e6be-3c21-b8a8-e92344183641"
access_token = "should-never-be-in-toml"
[accounts.kind]
kind = "microsoft"
"#;
    let err = AccountsIndex::from_toml_str(forbidden);
    assert!(matches!(err, Err(CoreError::InvalidConfig { .. })));
    Ok(())
}

#[test]
fn in_memory_vault_roundtrip_and_redaction() -> Result<()> {
    let vault = InMemoryVault::new();
    let id = Uuid::new_v4();
    let secrets = StoredSecrets {
        access_token: Some(SecretToken::new("super-secret-access-token")),
        refresh_token: Some(SecretToken::new("super-secret-refresh-token")),
        client_token: None,
    };

    let debug_text = format!("{secrets:?}");
    assert!(!debug_text.contains("super-secret-access-token"));
    assert!(!debug_text.contains("super-secret-refresh-token"));

    vault.store(id, &secrets)?;
    let loaded = vault.load(id)?;
    assert!(loaded.is_some());

    vault.delete(id)?;
    assert!(vault.load(id)?.is_none());
    Ok(())
}

fn write_accounts_file(path: &Path, content: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| CoreError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    fs::write(path, content).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })
}

#[test]
fn accounts_store_quarantines_sensitive_file_without_leaking_plaintext_backup() -> Result<()> {
    let guard = TempDirGuard::new("accounts-store-sensitive")?;
    let paths = LauncherPaths::from_root(guard.path());
    let store = AccountStore::from_paths(&paths);
    let secret_marker = "PLAINTEXT_LEAK_MUST_NOT_STAY_IN_BACKUP";
    let leaky_toml = format!(
        r#"
[[accounts]]
record_id = "550e8400-e29b-41d4-a716-446655440000"
username = "Leaky"
profile_uuid = "5627dd98-e6be-3c21-b8a8-e92344183641"
access_token = "{secret_marker}"
[accounts.kind]
kind = "microsoft"
"#
    );
    write_accounts_file(store.accounts_path(), &leaky_toml)?;

    let outcome = store.load()?;
    assert!(outcome.index.accounts.is_empty());
    assert!(!store.accounts_path().exists());

    match outcome.status {
        AccountLoadStatus::RecoveredFromCorruption { backup_path, .. } => {
            let backup_text = fs::read_to_string(&backup_path).map_err(|source| CoreError::Io {
                path: backup_path,
                source,
            })?;
            assert!(!backup_text.contains(secret_marker));
            assert!(backup_text.contains("Redacted"));
        }
        other => {
            return Err(CoreError::InvalidConfig {
                detail: format!("expected RecoveredFromCorruption, got {other:?}"),
            });
        }
    }
    Ok(())
}

#[test]
fn accounts_store_backs_up_corrupted_toml_verbatim() -> Result<()> {
    let guard = TempDirGuard::new("accounts-store-corrupted")?;
    let paths = LauncherPaths::from_root(guard.path());
    let store = AccountStore::from_paths(&paths);
    let broken_toml = "[[accounts\nmissing_bracket = true";
    write_accounts_file(store.accounts_path(), broken_toml)?;

    let outcome = store.load()?;
    assert!(outcome.index.accounts.is_empty());
    match outcome.status {
        AccountLoadStatus::RecoveredFromCorruption { backup_path, .. } => {
            let backup_text = fs::read_to_string(&backup_path).map_err(|source| CoreError::Io {
                path: backup_path,
                source,
            })?;
            assert_eq!(backup_text, broken_toml);
        }
        other => {
            return Err(CoreError::InvalidConfig {
                detail: format!("expected RecoveredFromCorruption, got {other:?}"),
            });
        }
    }
    Ok(())
}

#[test]
fn accounts_store_load_readonly_never_writes_or_creates_backup() -> Result<()> {
    let guard = TempDirGuard::new("accounts-store-readonly")?;
    let paths = LauncherPaths::from_root(guard.path());
    let store = AccountStore::from_paths(&paths);
    let mut backup_os = store.accounts_path().as_os_str().to_os_string();
    backup_os.push(".corrupted.bak");
    let backup_path = PathBuf::from(backup_os);

    assert!(store.load_readonly()?.is_none());
    assert!(!store.accounts_path().exists());
    assert!(!backup_path.exists());

    // 常规损坏返回 Err 且不生成备份
    let broken_toml = "not valid = [toml";
    write_accounts_file(store.accounts_path(), broken_toml)?;
    assert!(matches!(
        store.load_readonly(),
        Err(CoreError::InvalidConfig { .. })
    ));
    assert!(!backup_path.exists());
    assert!(store.accounts_path().exists());

    // 含敏感字段返回 Err 且不生成备份、不删除原文件
    let sensitive_toml = r#"
[[accounts]]
record_id = "550e8400-e29b-41d4-a716-446655440000"
username = "Leaky"
profile_uuid = "5627dd98-e6be-3c21-b8a8-e92344183641"
access_token = "still-there"
[accounts.kind]
kind = "microsoft"
"#;
    write_accounts_file(store.accounts_path(), sensitive_toml)?;
    assert!(matches!(
        store.load_readonly(),
        Err(CoreError::InvalidConfig { .. })
    ));
    assert!(!backup_path.exists());
    assert!(store.accounts_path().exists());
    Ok(())
}
