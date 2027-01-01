//! 统一账号编排服务（`AccountService`）核心实现。
//!
//! 负责协调非敏感账号索引（[`AccountStore`]）、敏感令牌存储（[`CredentialVault`]）
//! 以及各类认证协议流（离线 UUIDv3、微软正版 OAuth2/XBL/XSTS/MC 等）：
//! - 常规持久化模式下，索引原子落盘至 `accounts.toml`，令牌仅写入 OS Keyring；
//! - 当 OS Keyring 不可用时，支持调用方显式切换为内存临时会话（[`VaultMode::InMemorySession`]），
//!   全量状态与凭据均仅驻留内存、退出即毁、绝不落盘。

use std::sync::Arc;

use uuid::Uuid;

use super::persistence::{apply_upsert, spawn_blocking_vault, upsert_account_persistent};
use crate::auth::keyring::OsKeyringVault;
use crate::auth::model::{AccountKind, AccountSummary, SkinModelVariant, StoredSecrets};
use crate::auth::store::{AccountLoadOutcome, AccountLoadStatus, AccountStore, AccountsIndex};
use crate::auth::vault::{CredentialVault, InMemoryVault};
use crate::error::{CoreError, Result, VaultErrorKind};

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

    /// 在 OS Keyring 不可用时显式切换为内存临时会话模式。
    ///
    /// 通过只读方式加载现有索引（缺失则使用空索引）；若索引文件损坏、不可读或含敏感键，
    /// 直接返回 `Err` 且绝不写盘或创建 `.corrupted.bak`。
    pub fn switch_to_in_memory_session(&mut self) -> Result<()> {
        if self.vault_mode == VaultMode::InMemorySession {
            return Ok(());
        }
        let initial_index = self.store.load_readonly()?.unwrap_or_default();
        self.vault = Arc::new(InMemoryVault::new());
        self.vault_mode = VaultMode::InMemorySession;
        self.session_index = Some(initial_index);
        Ok(())
    }

    /// 加载并列出全部已登记的非敏感账号索引（含加载状态诊断）。
    pub fn load_index(&self) -> Result<AccountLoadOutcome> {
        if let Some(index) = &self.session_index {
            return Ok(AccountLoadOutcome {
                index: index.clone(),
                status: AccountLoadStatus::Loaded,
            });
        }
        self.store.load()
    }

    /// 在异步上下文中非阻塞地加载账号索引。
    pub(super) async fn load_index_async(&self) -> Result<AccountLoadOutcome> {
        if let Some(index) = &self.session_index {
            return Ok(AccountLoadOutcome {
                index: index.clone(),
                status: AccountLoadStatus::Loaded,
            });
        }
        let store = self.store.clone();
        spawn_blocking_vault(VaultErrorKind::Read, "load accounts index", move || {
            store.load()
        })
        .await
    }

    /// 返回全部已登记的非敏感账号列表。
    pub fn list_accounts(&self) -> Result<Vec<AccountSummary>> {
        Ok(self.load_index()?.index.accounts)
    }

    /// 返回当前选中的活跃账号摘要（若无账号则返回 `Ok(None)`）。
    pub fn active_account(&self) -> Result<Option<AccountSummary>> {
        let index = self.load_index()?.index;
        let Some(active_id) = index.active_account_id else {
            return Ok(None);
        };
        Ok(index
            .accounts
            .into_iter()
            .find(|a| a.record_id == active_id))
    }

    /// 根据 `record_id` 查询单个账号摘要。
    pub fn get_account(&self, record_id: Uuid) -> Result<Option<AccountSummary>> {
        let index = self.load_index()?.index;
        Ok(index
            .accounts
            .into_iter()
            .find(|a| a.record_id == record_id))
    }

    /// 在异步上下文中非阻塞地按 `record_id` 查询单个账号摘要。
    pub(super) async fn get_account_async(
        &self,
        record_id: Uuid,
    ) -> Result<Option<AccountSummary>> {
        let index = self.load_index_async().await?.index;
        Ok(index
            .accounts
            .into_iter()
            .find(|a| a.record_id == record_id))
    }

    /// 从凭据库读取指定账号的敏感令牌。
    pub fn load_secrets(&self, record_id: Uuid) -> Result<Option<StoredSecrets>> {
        self.vault.load(record_id)
    }

    /// 在异步上下文中非阻塞地读取指定账号的敏感令牌。
    pub async fn load_secrets_async(&self, record_id: Uuid) -> Result<Option<StoredSecrets>> {
        let vault = Arc::clone(&self.vault);
        spawn_blocking_vault(VaultErrorKind::Read, "load credentials", move || {
            vault.load(record_id)
        })
        .await
    }

    /// 使用 Mojang `OfflinePlayer:<username>` UUIDv3 规范登记离线账号（同 UUID 复用原 `record_id` 与已绑定皮肤）。
    pub fn add_offline_account(
        &mut self,
        username: impl Into<String>,
        set_active: bool,
    ) -> Result<AccountSummary> {
        let offline = mc_authkit::offline::authenticate(username)?;
        let index = self.load_index()?.index;
        let existing = index
            .accounts
            .iter()
            .find(|i| matches!(i.kind, AccountKind::Offline) && i.profile_uuid == offline.uuid);
        let record_id = existing.map_or_else(Uuid::new_v4, |i| i.record_id);
        let offline_skin_id = existing.and_then(|i| i.offline_skin_id);
        let offline_skin_variant = existing.and_then(|i| i.offline_skin_variant);

        let summary = AccountSummary {
            record_id,
            username: offline.username,
            profile_uuid: offline.uuid,
            kind: AccountKind::Offline,
            skin_url: None,
            token_expires_at: None,
            offline_skin_id,
            offline_skin_variant,
        };
        self.upsert_account(summary, None, set_active)
    }

    /// 为离线账号绑定或清除本地衣柜皮肤（含 Classic / Slim 模型变体）并持久化。
    pub fn set_offline_skin(
        &mut self,
        record_id: Uuid,
        skin_id: Option<Uuid>,
        variant: Option<SkinModelVariant>,
    ) -> Result<AccountSummary> {
        let mut index = self.load_index()?.index;
        let Some(target) = index
            .accounts
            .iter_mut()
            .find(|item| item.record_id == record_id)
        else {
            return Err(CoreError::InvalidConfig {
                detail: format!("account record '{record_id}' not found"),
            });
        };
        if !matches!(target.kind, AccountKind::Offline) {
            return Err(CoreError::InvalidConfig {
                detail: format!("account record '{record_id}' is not an offline account"),
            });
        }
        target.offline_skin_id = skin_id;
        target.offline_skin_variant = skin_id.and(variant);
        let updated = target.clone();
        self.save_index(index)?;
        Ok(updated)
    }

    /// 在异步上下文中非阻塞地为离线账号绑定或清除本地衣柜皮肤并持久化。
    pub async fn set_offline_skin_async(
        &mut self,
        record_id: Uuid,
        skin_id: Option<Uuid>,
        variant: Option<SkinModelVariant>,
    ) -> Result<AccountSummary> {
        match self.vault_mode {
            VaultMode::Persistent => {
                let store = self.store.clone();
                spawn_blocking_vault(VaultErrorKind::Write, "set offline skin", move || {
                    let mut index = store.load()?.index;
                    let Some(target) = index
                        .accounts
                        .iter_mut()
                        .find(|item| item.record_id == record_id)
                    else {
                        return Err(CoreError::InvalidConfig {
                            detail: format!("account record '{record_id}' not found"),
                        });
                    };
                    if !matches!(target.kind, AccountKind::Offline) {
                        return Err(CoreError::InvalidConfig {
                            detail: format!(
                                "account record '{record_id}' is not an offline account"
                            ),
                        });
                    }
                    target.offline_skin_id = skin_id;
                    target.offline_skin_variant = skin_id.and(variant);
                    let updated = target.clone();
                    store.save(&index)?;
                    Ok(updated)
                })
                .await
            }
            VaultMode::InMemorySession => self.set_offline_skin(record_id, skin_id, variant),
        }
    }

    /// 更新指定账号的远端皮肤纹理 URL 并持久化至账号索引。
    pub fn update_account_skin_url(
        &mut self,
        record_id: Uuid,
        skin_url: Option<String>,
    ) -> Result<AccountSummary> {
        let mut index = self.load_index()?.index;
        let Some(target) = index
            .accounts
            .iter_mut()
            .find(|item| item.record_id == record_id)
        else {
            return Err(CoreError::InvalidConfig {
                detail: format!("account record '{record_id}' not found"),
            });
        };
        target.skin_url = skin_url;
        let updated = target.clone();
        self.save_index(index)?;
        Ok(updated)
    }

    /// 在异步上下文中非阻塞地更新指定账号的远端皮肤纹理 URL 并持久化。
    pub async fn update_account_skin_url_async(
        &mut self,
        record_id: Uuid,
        skin_url: Option<String>,
    ) -> Result<AccountSummary> {
        match self.vault_mode {
            VaultMode::Persistent => {
                let store = self.store.clone();
                spawn_blocking_vault(
                    VaultErrorKind::Write,
                    "update account skin url",
                    move || {
                        let mut index = store.load()?.index;
                        let Some(target) = index
                            .accounts
                            .iter_mut()
                            .find(|item| item.record_id == record_id)
                        else {
                            return Err(CoreError::InvalidConfig {
                                detail: format!("account record '{record_id}' not found"),
                            });
                        };
                        target.skin_url = skin_url;
                        let updated = target.clone();
                        store.save(&index)?;
                        Ok(updated)
                    },
                )
                .await
            }
            VaultMode::InMemorySession => self.update_account_skin_url(record_id, skin_url),
        }
    }

    /// 新增或更新一个账号记录及其敏感令牌。
    ///
    /// 写入顺序遵循安全优先：若存在非空敏感令牌，先写入 [`CredentialVault`]；
    /// 仅当凭据写入成功后才更新非敏感索引，并在索引加载/保存失败时尽力清理刚写入的新孤立凭据。
    pub fn upsert_account(
        &mut self,
        summary: AccountSummary,
        secrets: Option<&StoredSecrets>,
        set_active: bool,
    ) -> Result<AccountSummary> {
        match self.vault_mode {
            VaultMode::Persistent => upsert_account_persistent(
                &self.store,
                self.vault.as_ref(),
                summary,
                secrets,
                set_active,
            ),
            VaultMode::InMemorySession => {
                if let Some(payload) = secrets.filter(|p| !p.is_empty()) {
                    self.vault.store(summary.record_id, payload)?;
                }
                let index = self
                    .session_index
                    .get_or_insert_with(AccountsIndex::default);
                apply_upsert(index, &summary, set_active);
                Ok(summary)
            }
        }
    }

    /// 在异步上下文中非阻塞地新增或更新账号及其敏感令牌。
    pub(super) async fn upsert_account_async(
        &mut self,
        summary: AccountSummary,
        secrets: Option<StoredSecrets>,
        set_active: bool,
    ) -> Result<AccountSummary> {
        match self.vault_mode {
            VaultMode::Persistent => {
                let store = self.store.clone();
                let vault = Arc::clone(&self.vault);
                spawn_blocking_vault(VaultErrorKind::Write, "upsert account", move || {
                    upsert_account_persistent(
                        &store,
                        vault.as_ref(),
                        summary,
                        secrets.as_ref(),
                        set_active,
                    )
                })
                .await
            }
            VaultMode::InMemorySession => {
                self.upsert_account(summary, secrets.as_ref(), set_active)
            }
        }
    }

    /// 切换当前活跃账号；若目标 `record_id` 不存在则返回 [`CoreError::InvalidConfig`]。
    pub fn set_active_account(&mut self, record_id: Uuid) -> Result<AccountSummary> {
        let mut index = self.load_index()?.index;
        let Some(target) = index.find(record_id).cloned() else {
            let detail = format!("account record '{record_id}' not found");
            return Err(CoreError::InvalidConfig { detail });
        };

        index.active_account_id = Some(record_id);
        self.save_index(index)?;
        Ok(target)
    }

    /// 删除指定账号并联动清理其 OS Keyring 关联分片；账号不存在时幂等返回 `Ok(None)`。
    ///
    /// 若底层 Keyring 处于不可用状态，仅记录警告并继续移除本地索引，避免锁死用户删号操作。
    pub fn remove_account(&mut self, record_id: Uuid) -> Result<Option<AccountSummary>> {
        let mut index = self.load_index()?.index;
        let Some(pos) = index.accounts.iter().position(|i| i.record_id == record_id) else {
            return Ok(None);
        };

        let removed = index.accounts.remove(pos);
        if !matches!(removed.kind, AccountKind::Offline) {
            match self.vault.delete(record_id) {
                Ok(()) => {}
                Err(CoreError::KeyringUnavailable { detail }) => {
                    tracing::warn!(
                        %record_id,
                        %detail,
                        "凭据库不可用，跳过凭据删除并继续移除本地账号索引"
                    );
                }
                Err(err) => return Err(err),
            }
        }

        if index.active_account_id == Some(record_id) {
            index.active_account_id = index.accounts.first().map(|item| item.record_id);
        }
        index.normalize_active_account();
        self.save_index(index)?;
        Ok(Some(removed))
    }

    /// 保存索引：持久化模式原子写盘，内存会话模式仅更新内存副本。
    fn save_index(&mut self, index: AccountsIndex) -> Result<()> {
        match self.vault_mode {
            VaultMode::Persistent => self.store.save(&index),
            VaultMode::InMemorySession => {
                self.session_index = Some(index);
                Ok(())
            }
        }
    }
}
