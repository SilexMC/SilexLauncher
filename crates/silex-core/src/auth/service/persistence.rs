//! 账号索引与凭据库持久化辅助函数。

use uuid::Uuid;

use crate::auth::model::{AccountSummary, StoredSecrets};
use crate::auth::store::{AccountStore, AccountsIndex};
use crate::auth::vault::CredentialVault;
use crate::error::{CoreError, Result, VaultErrorKind};

/// 持久化模式的共享写入逻辑：先写凭据，再读改写索引，失败时尽力清理新产生的孤立凭据。
pub(super) fn upsert_account_persistent(
    store: &AccountStore,
    vault: &dyn CredentialVault,
    summary: AccountSummary,
    secrets: Option<&StoredSecrets>,
    set_active: bool,
) -> Result<AccountSummary> {
    let wrote_secrets = match secrets.filter(|payload| !payload.is_empty()) {
        Some(payload) => {
            vault.store(summary.record_id, payload)?;
            true
        }
        None => false,
    };

    let id = summary.record_id;
    let mut index = match store.load() {
        Ok(outcome) => outcome.index,
        Err(err) => {
            if wrote_secrets {
                cleanup_orphaned_secrets(vault, id);
            }
            return Err(err);
        }
    };

    let existed = index.accounts.iter().any(|item| item.record_id == id);
    apply_upsert(&mut index, &summary, set_active);

    if let Err(err) = store.save(&index) {
        if wrote_secrets && !existed {
            cleanup_orphaned_secrets(vault, id);
        }
        return Err(err);
    }
    Ok(summary)
}

/// 在索引内存中执行账号记录的新增或更新，并维护活跃账号指针。
pub(super) fn apply_upsert(index: &mut AccountsIndex, summary: &AccountSummary, set_active: bool) {
    let id = summary.record_id;
    match index.accounts.iter_mut().find(|i| i.record_id == id) {
        Some(existing) => *existing = summary.clone(),
        None => index.accounts.push(summary.clone()),
    }
    if set_active || index.active_account_id.is_none() {
        index.active_account_id = Some(id);
    }
    index.normalize_active_account();
}

/// 索引读写失败后尽力清理孤立凭据，仅记录警告。
fn cleanup_orphaned_secrets(vault: &dyn CredentialVault, record_id: Uuid) {
    if let Err(cleanup_err) = vault.delete(record_id) {
        tracing::warn!(
            %record_id,
            error = %cleanup_err,
            "索引操作失败后尽力清理孤立凭据失败"
        );
    }
}

/// 在 Tokio 阻塞线程池上执行同步磁盘或 Keyring 操作，防止阻塞异步运行时工作线程。
pub(super) async fn spawn_blocking_vault<T, F>(
    kind: VaultErrorKind,
    action: &'static str,
    task: F,
) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T> + Send + 'static,
{
    tokio::task::spawn_blocking(task)
        .await
        .map_err(|err| CoreError::Vault {
            kind,
            detail: format!("background task failed during {action}: {err}"),
        })?
}
