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
