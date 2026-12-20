//! 账号编排模型与 OS Keyring 凭据存储抽象。
//!
//! 认证协议全部委托给 [`mc_authkit`]；本模块负责将“非敏感账号索引”与“敏感令牌凭据”严格分层，
//! 并通过 [`CredentialVault`] 约束 v0.1 仅使用操作系统原生凭据库（OS Keyring）。

use std::collections::HashMap;
use std::sync::RwLock;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use mc_authkit;
use mc_authkit::SecretToken;

use crate::error::{CoreError, Result};

/// OS Keyring 中注册的统一服务标识名。
pub const KEYRING_SERVICE_NAME: &str = "org.silexmc.SilexLauncher";

/// 账号类型分类。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AccountKind {
    /// 微软正版账号。
    Microsoft,
    /// Yggdrasil / authlib-injector 第三方认证账号。
    Yggdrasil {
        /// 规范化后的 ALI API 根地址。
        api_root: String,
        /// 用于 `-Dauthlibinjector.yggdrasil.prefetched` 的原文 Base64 编码元数据。
        prefetched_base64: Option<String>,
    },
    /// 离线账号（UUIDv3）。
    Offline,
}

/// 可持久化到本地配置文件的非敏感账号摘要（严禁包含任何令牌字段）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSummary {
    /// 启动器内部账号记录 ID，同时用作 OS Keyring 的凭据键。
    pub record_id: Uuid,
    /// 游戏角色名称。
    pub username: String,
    /// 游戏角色 UUID。
    pub profile_uuid: Uuid,
    /// 账号认证类型及公开元信息。
    pub kind: AccountKind,
}

/// 存入 OS Keyring 的敏感令牌载荷。
///
/// 所有字段统一包装在 [`SecretToken`] 中：`Debug` 输出恒为 `[REDACTED]`，释放时自动清零内存。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredSecrets {
    /// 游戏会话访问令牌（离线账号可为空）。
    pub access_token: Option<SecretToken>,
    /// 微软 OAuth2 刷新令牌（用于静默续期）。
    pub refresh_token: Option<SecretToken>,
    /// Yggdrasil 客户端标识令牌。
    pub client_token: Option<SecretToken>,
}

/// 凭据安全存储抽象。
///
/// 生产环境由 OS Keyring 后端实现；单元测试与“Keyring 不可用时的内存临时会话”使用 [`InMemoryVault`]。
pub trait CredentialVault: Send + Sync {
    /// 写入或覆盖指定账号的敏感令牌。
    fn store(&self, record_id: Uuid, secrets: &StoredSecrets) -> Result<()>;

    /// 读取指定账号的敏感令牌；若不存在返回 `Ok(None)`。
    fn load(&self, record_id: Uuid) -> Result<Option<StoredSecrets>>;

    /// 删除指定账号的敏感令牌。
    fn delete(&self, record_id: Uuid) -> Result<()>;
}

/// 仅存于进程内存中的凭据库实现。
///
/// 仅用于单元测试，或在 OS Keyring 不可用时的“本次会话有效、退出即毁”安全降级，绝不写盘。
#[derive(Debug, Default)]
pub struct InMemoryVault {
    entries: RwLock<HashMap<Uuid, StoredSecrets>>,
}

impl InMemoryVault {
    /// 创建一个空的内存凭据库。
    pub fn new() -> Self {
        Self::default()
    }
}

impl CredentialVault for InMemoryVault {
    fn store(&self, record_id: Uuid, secrets: &StoredSecrets) -> Result<()> {
        let mut guard = self.entries.write().map_err(|_| CoreError::Vault {
            detail: "in-memory vault lock poisoned".to_owned(),
        })?;
        guard.insert(record_id, secrets.clone());
        Ok(())
    }

    fn load(&self, record_id: Uuid) -> Result<Option<StoredSecrets>> {
        let guard = self.entries.read().map_err(|_| CoreError::Vault {
            detail: "in-memory vault lock poisoned".to_owned(),
        })?;
        Ok(guard.get(&record_id).cloned())
    }

    fn delete(&self, record_id: Uuid) -> Result<()> {
        let mut guard = self.entries.write().map_err(|_| CoreError::Vault {
            detail: "in-memory vault lock poisoned".to_owned(),
        })?;
        guard.remove(&record_id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
