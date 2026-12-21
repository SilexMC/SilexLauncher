//! 统一账号编排服务（`AccountService`）。
//!
//! 负责协调非敏感账号索引（[`AccountStore`]）、敏感令牌存储（[`CredentialVault`]）
//! 以及各类认证协议流（离线 UUIDv3、微软正版 OAuth2/XBL/XSTS/MC 等）：
//! - 常规持久化模式下，索引原子落盘至 `accounts.toml`，令牌仅写入 OS Keyring；
//! - 当 OS Keyring 不可用时，支持调用方显式切换为内存临时会话（[`VaultMode::InMemorySession`]），
//!   全量状态与凭据均仅驻留内存、退出即毁、绝不落盘。

mod microsoft;
mod yggdrasil;

pub use microsoft::DEFAULT_TOKEN_REFRESH_LEEWAY;
pub use yggdrasil::{PendingYggdrasilSelection, YggdrasilLoginOutcome};

use std::sync::Arc;

use uuid::Uuid;

use super::keyring::OsKeyringVault;
use super::model::{AccountKind, AccountSummary, StoredSecrets};
use super::store::{AccountLoadOutcome, AccountStore, AccountsIndex};
use super::vault::{CredentialVault, InMemoryVault};
use crate::error::{CoreError, Result};

/// 账号服务的凭据与索引存储运行模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultMode {
    /// 持久化模式：非敏感索引落盘至 `accounts.toml`，敏感凭据写入 OS Keyring（或注入的后端）。
    Persistent,
    /// 内存临时会话模式：OS Keyring 不可用时的显式安全降级，索引与凭据均仅存于内存、绝不写盘。
    InMemorySession,
}

/// 统一账号编排与生命周期管理服务。
pub struct AccountService {
    store: AccountStore,
    vault: Arc<dyn CredentialVault>,
    vault_mode: VaultMode,
    session_index: Option<AccountsIndex>,
}

impl std::fmt::Debug for AccountService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountService")
            .field("accounts_path", &self.store.accounts_path())
            .field("vault_mode", &self.vault_mode)
            .finish()
    }
}

impl AccountService {
    /// 使用操作系统原生 Keyring 构造持久化账号服务。
    #[must_use]
    pub fn with_os_keyring(store: AccountStore) -> Self {
        Self::with_vault(store, Arc::new(OsKeyringVault::new()))
    }

    /// 使用指定的 [`CredentialVault`] 构造持久化账号服务（便于测试注入或自定义后端）。
    #[must_use]
    pub fn with_vault(store: AccountStore, vault: Arc<dyn CredentialVault>) -> Self {
        Self {
            store,
            vault,
            vault_mode: VaultMode::Persistent,
            session_index: None,
        }
    }

    /// 以显式内存临时会话模式构造账号服务（仅驻留内存、绝不落盘）。
    #[must_use]
    pub fn in_memory_session(store: AccountStore) -> Self {
        Self {
            store,
            vault: Arc::new(InMemoryVault::new()),
            vault_mode: VaultMode::InMemorySession,
            session_index: Some(AccountsIndex::default()),
        }
    }

    /// 返回当前运行模式（持久化 / 内存临时会话）。
    #[must_use]
    pub fn vault_mode(&self) -> VaultMode {
        self.vault_mode
    }

    /// 返回底层账号索引存储引用。
    #[must_use]
    pub fn store(&self) -> &AccountStore {
        &self.store
    }

    /// 在 OS Keyring 不可用时，由调用方显式切换为内存临时会话模式（切换后不再写盘）。
    ///
    /// 若磁盘已有可读的非敏感索引，会将其快照载入内存会话供只读展示，后续新增/修改均不落盘。
    pub fn switch_to_in_memory_session(&mut self) {
        if self.vault_mode == VaultMode::InMemorySession {
            return;
        }
        let initial_index = self
            .store
            .load()
            .map(|outcome| outcome.index)
            .unwrap_or_default();
        self.vault = Arc::new(InMemoryVault::new());
        self.vault_mode = VaultMode::InMemorySession;
        self.session_index = Some(initial_index);
    }

    /// 加载并列出全部已登记的非敏感账号索引（含加载状态诊断）。
    pub fn load_index(&self) -> Result<AccountLoadOutcome> {
        if let Some(index) = &self.session_index {
            return Ok(AccountLoadOutcome {
                index: index.clone(),
                status: super::store::AccountLoadStatus::Loaded,
            });
        }
        self.store.load()
    }

    /// 返回全部已登记的非敏感账号列表。
    pub fn list_accounts(&self) -> Result<Vec<AccountSummary>> {
        Ok(self.load_index()?.index.accounts)
    }

    /// 返回当前选中的活跃账号摘要（若无账号则返回 `Ok(None)`）。
    pub fn active_account(&self) -> Result<Option<AccountSummary>> {
        let index = self.load_index()?.index;
        Ok(index.active_account().cloned())
    }

    /// 根据 `record_id` 查询单个账号摘要。
    pub fn get_account(&self, record_id: Uuid) -> Result<Option<AccountSummary>> {
        let index = self.load_index()?.index;
        Ok(index.find(record_id).cloned())
    }

    /// 从凭据库读取指定账号的敏感令牌。
    pub fn load_secrets(&self, record_id: Uuid) -> Result<Option<StoredSecrets>> {
        self.vault.load(record_id)
    }

    /// 使用 Mojang `OfflinePlayer:<username>` UUIDv3 规范创建并登记离线账号。
    ///
    /// 若已存在相同 UUID 的离线账号，则复用原 `record_id` 更新记录，避免重复条目。
    pub fn add_offline_account(
        &mut self,
        username: impl Into<String>,
        set_active: bool,
    ) -> Result<AccountSummary> {
        let offline = mc_authkit::offline::authenticate(username)?;
        let index = self.load_index()?.index;
        let record_id = index
            .accounts
            .iter()
            .find(|item| {
                matches!(item.kind, AccountKind::Offline) && item.profile_uuid == offline.uuid
            })
            .map_or_else(Uuid::new_v4, |item| item.record_id);

        let summary = AccountSummary {
            record_id,
            username: offline.username,
            profile_uuid: offline.uuid,
            kind: AccountKind::Offline,
            skin_url: None,
            token_expires_at: None,
        };
        self.upsert_account(summary, None, set_active)
    }

    /// 新增或更新一个账号记录及其敏感令牌。
    ///
    /// 写入顺序遵循安全优先：若存在非空敏感令牌，先写入 [`CredentialVault`]；
    /// 仅当凭据写入成功后才更新非敏感索引，避免 Keyring 不可用时产生“半成品”落盘记录。
    pub fn upsert_account(
        &mut self,
        summary: AccountSummary,
        secrets: Option<&StoredSecrets>,
        set_active: bool,
    ) -> Result<AccountSummary> {
        if let Some(payload) = secrets
            && !payload.is_empty()
        {
            self.vault.store(summary.record_id, payload)?;
        }

        let mut index = self.load_index()?.index;
        if let Some(existing) = index
            .accounts
            .iter_mut()
            .find(|item| item.record_id == summary.record_id)
        {
            *existing = summary.clone();
        } else {
            index.accounts.push(summary.clone());
        }

        if set_active || index.active_account_id.is_none() {
            index.active_account_id = Some(summary.record_id);
        }
        index.normalize_active_account();
        self.save_index(&index)?;
        Ok(summary)
    }

    /// 切换当前活跃账号；若目标 `record_id` 不存在则返回 [`CoreError::InvalidConfig`]。
    pub fn set_active_account(&mut self, record_id: Uuid) -> Result<AccountSummary> {
        let mut index = self.load_index()?.index;
        let Some(target) = index.find(record_id).cloned() else {
            return Err(CoreError::InvalidConfig {
                detail: format!("account record '{record_id}' not found"),
            });
        };

        index.active_account_id = Some(record_id);
        self.save_index(&index)?;
        Ok(target)
    }

    /// 删除指定账号并联动清理其 OS Keyring 中的全部关联分键与分片。
    ///
    /// 若账号不存在，返回 `Ok(None)`（幂等）。
    pub fn remove_account(&mut self, record_id: Uuid) -> Result<Option<AccountSummary>> {
        let mut index = self.load_index()?.index;
        let Some(pos) = index
            .accounts
            .iter()
            .position(|item| item.record_id == record_id)
        else {
            return Ok(None);
        };

        let removed = index.accounts.remove(pos);
        if !matches!(removed.kind, AccountKind::Offline) {
            self.vault.delete(record_id)?;
        }

        if index.active_account_id == Some(record_id) {
            index.active_account_id = index.accounts.first().map(|item| item.record_id);
        }
        index.normalize_active_account();
        self.save_index(&index)?;
        Ok(Some(removed))
    }

    /// 保存索引：持久化模式原子写盘，内存会话模式仅更新内存副本。
    fn save_index(&mut self, index: &AccountsIndex) -> Result<()> {
        match self.vault_mode {
            VaultMode::Persistent => self.store.save(index),
            VaultMode::InMemorySession => {
                self.session_index = Some(index.clone());
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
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
        let raw_toml =
            fs::read_to_string(paths.accounts_file()).map_err(|source| CoreError::Io {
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
}
