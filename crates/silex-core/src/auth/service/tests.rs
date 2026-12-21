use std::fs;
use std::path::{Path, PathBuf};

use mc_authkit::SecretToken;

use super::*;
use crate::config::LauncherPaths;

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

/// 模拟始终不可用的 OS Keyring，用于验证故障拦截与显式内存会话降级。
struct FailingVault;

impl CredentialVault for FailingVault {
    fn store(&self, _record_id: Uuid, _secrets: &StoredSecrets) -> Result<()> {
        Err(CoreError::KeyringUnavailable {
            detail: "simulated unavailable keyring".to_owned(),
        })
    }

    fn load(&self, _record_id: Uuid) -> Result<Option<StoredSecrets>> {
        Err(CoreError::KeyringUnavailable {
            detail: "simulated unavailable keyring".to_owned(),
        })
    }

    fn delete(&self, _record_id: Uuid) -> Result<()> {
        Err(CoreError::KeyringUnavailable {
            detail: "simulated unavailable keyring".to_owned(),
        })
    }
}

#[test]
fn account_service_crud_and_vault_cleanup() -> Result<()> {
    let guard = TempDirGuard::new("acct-service-crud")?;
    let paths = LauncherPaths::from_root(guard.path());
    let store = AccountStore::from_paths(&paths);
    let vault = Arc::new(InMemoryVault::new());
    let mut service = AccountService::with_vault(store, vault.clone());

    let offline = service.add_offline_account("Steve", true)?;
    let offline_id = offline.record_id;
    assert_eq!(
        offline.profile_uuid.to_string(),
        "5627dd98-e6be-3c21-b8a8-e92344183641"
    );

    // 重复添加同名离线账号应复用 record_id 而非产生重复记录
    let offline_again = service.add_offline_account("Steve", true)?;
    assert_eq!(offline_again.record_id, offline_id);
    assert_eq!(service.list_accounts()?.len(), 1);

    let ms_id = Uuid::new_v4();
    let ms = AccountSummary {
        record_id: ms_id,
        username: "Alex".to_owned(),
        profile_uuid: Uuid::new_v4(),
        kind: AccountKind::Microsoft,
        skin_url: Some("https://textures.minecraft.net/texture/demo".to_owned()),
        token_expires_at: Some(1_900_000_000),
    };
    let secrets = StoredSecrets {
        access_token: Some(SecretToken::new("ms-access-secret")),
        refresh_token: Some(SecretToken::new("ms-refresh-secret")),
        client_token: None,
    };
    service.upsert_account(ms, Some(&secrets), false)?;

    // 验证 accounts.toml 不包含任何敏感令牌原文
    let raw_toml = fs::read_to_string(paths.accounts_file()).map_err(|source| CoreError::Io {
        path: paths.accounts_file(),
        source,
    })?;
    assert!(!raw_toml.contains("ms-access-secret"));
    assert!(!raw_toml.contains("ms-refresh-secret"));

    assert_eq!(service.list_accounts()?.len(), 2);
    assert_eq!(
        service.active_account()?.map(|item| item.record_id),
        Some(offline_id)
    );

    service.set_active_account(ms_id)?;
    assert_eq!(
        service.active_account()?.map(|item| item.record_id),
        Some(ms_id)
    );
    assert!(service.load_secrets(ms_id)?.is_some());

    // 删除微软账号后联动清理凭据库并自动回切活跃账号
    let removed = service.remove_account(ms_id)?;
    assert_eq!(removed.map(|item| item.record_id), Some(ms_id));
    assert!(vault.load(ms_id)?.is_none());
    assert_eq!(
        service.active_account()?.map(|item| item.record_id),
        Some(offline_id)
    );
    Ok(())
}

#[test]
fn keyring_unavailable_blocks_disk_write_until_explicit_memory_fallback() -> Result<()> {
    let guard = TempDirGuard::new("acct-service-fallback")?;
    let paths = LauncherPaths::from_root(guard.path());
    let store = AccountStore::from_paths(&paths);
    let mut service = AccountService::with_vault(store, Arc::new(FailingVault));

    let ms_id = Uuid::new_v4();
    let ms = AccountSummary {
        record_id: ms_id,
        username: "Notch".to_owned(),
        profile_uuid: Uuid::new_v4(),
        kind: AccountKind::Microsoft,
        skin_url: None,
        token_expires_at: None,
    };
    let secrets = StoredSecrets {
        access_token: Some(SecretToken::new("secret-token-should-not-hit-disk")),
        refresh_token: None,
        client_token: None,
    };

    let err = service.upsert_account(ms.clone(), Some(&secrets), true);
    assert!(matches!(err, Err(CoreError::KeyringUnavailable { .. })));
    assert!(!paths.accounts_file().exists());

    // 显式切换到内存临时会话后可正常登录使用，但仍绝不落盘
    service.switch_to_in_memory_session();
    assert_eq!(service.vault_mode(), VaultMode::InMemorySession);

    service.upsert_account(ms, Some(&secrets), true)?;
    assert!(!paths.accounts_file().exists());
    assert_eq!(service.list_accounts()?.len(), 1);
    assert_eq!(
        service
            .load_secrets(ms_id)?
            .and_then(|s| s.access_token)
            .map(|t| t.expose_secret().to_owned()),
        Some("secret-token-should-not-hit-disk".to_owned())
    );
    Ok(())
}
