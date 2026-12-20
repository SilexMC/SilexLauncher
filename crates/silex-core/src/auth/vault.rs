//! 凭据安全存储抽象与内存凭据库实现。

use std::collections::HashMap;
use std::sync::RwLock;

use uuid::Uuid;

use super::model::StoredSecrets;
use crate::error::{CoreError, Result};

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
    use mc_authkit::SecretToken;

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
