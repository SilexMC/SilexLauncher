//! 操作系统原生 Keyring 底层读写抽象与错误脱敏映射。

use crate::error::{CoreError, Result, VaultErrorKind};

/// 底层 Keyring 读写抽象，用于隔离原生 OS 后端与确定性单元测试替身。
pub(super) trait KeyringBackend: Send + Sync {
    /// 检查当前 Keyring 后端是否可用。
    #[cfg(test)]
    fn check_availability(&self) -> Result<()>;

    /// 写入原始字节凭据。
    fn set_secret(&self, service: &str, key: &str, secret: &[u8]) -> Result<()>;

    /// 读取原始字节凭据；条目不存在时返回 `Ok(None)`。
    fn get_secret(&self, service: &str, key: &str) -> Result<Option<Vec<u8>>>;

    /// 删除指定键对应的凭据；条目不存在时应视为幂等成功。
    fn delete_secret(&self, service: &str, key: &str) -> Result<()>;
}

/// 基于 `keyring` crate 的操作系统原生凭据库后端。
#[derive(Debug, Default)]
pub(super) struct NativeKeyringBackend;

impl KeyringBackend for NativeKeyringBackend {
    #[cfg(test)]
    fn check_availability(&self) -> Result<()> {
        if let Err(err) = keyring::Entry::store_status() {
            return Err(CoreError::KeyringUnavailable {
                detail: sanitize_keyring_error(err),
            });
        }
        Ok(())
    }

    fn set_secret(&self, service: &str, key: &str, secret: &[u8]) -> Result<()> {
        let entry = open_native_entry(service, key, VaultErrorKind::Write)?;
        entry
            .set_secret(secret)
            .map_err(|err| map_keyring_error(VaultErrorKind::Write, err))
    }

    fn get_secret(&self, service: &str, key: &str) -> Result<Option<Vec<u8>>> {
        let entry = open_native_entry(service, key, VaultErrorKind::Read)?;
        match entry.get_secret() {
            Ok(bytes) => Ok(Some(bytes)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(map_keyring_error(VaultErrorKind::Read, err)),
        }
    }

    fn delete_secret(&self, service: &str, key: &str) -> Result<()> {
        let entry = open_native_entry(service, key, VaultErrorKind::Delete)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(map_keyring_error(VaultErrorKind::Delete, err)),
        }
    }
}

/// 创建原生 Keyring 条目句柄，并将初始化失败统一映射为 [`CoreError::KeyringUnavailable`]。
fn open_native_entry(service: &str, key: &str, kind: VaultErrorKind) -> Result<keyring::Entry> {
    if let Err(init_err) = keyring::Entry::store_status() {
        return Err(CoreError::KeyringUnavailable {
            detail: sanitize_keyring_error(init_err),
        });
    }
    keyring::Entry::new(service, key).map_err(|err| map_keyring_error(kind, err))
}

/// 将 `keyring::Error` 精确映射为 `CoreError`，严格避免暴露任何敏感凭据字节。
fn map_keyring_error(kind: VaultErrorKind, err: keyring::Error) -> CoreError {
    match err {
        keyring::Error::NoStorageAccess(_)
        | keyring::Error::NoDefaultStore
        | keyring::Error::PlatformFailure(_)
        | keyring::Error::NotSupportedByStore(_) => CoreError::KeyringUnavailable {
            detail: sanitize_keyring_error(&err),
        },
        keyring::Error::BadEncoding(_) => CoreError::Vault {
            kind: VaultErrorKind::Corrupted,
            detail: "keyring entry payload has invalid encoding".to_owned(),
        },
        keyring::Error::BadDataFormat(_, _) => CoreError::Vault {
            kind: VaultErrorKind::Corrupted,
            detail: "keyring entry payload has invalid format".to_owned(),
        },
        keyring::Error::TooLong(attr, limit) => CoreError::Vault {
            kind,
            detail: format!("keyring attribute '{attr}' exceeded platform limit of {limit}"),
        },
        keyring::Error::Invalid(attr, reason) => CoreError::Vault {
            kind,
            detail: format!("invalid keyring attribute '{attr}': {reason}"),
        },
        keyring::Error::Ambiguous(items) => CoreError::Vault {
            kind,
            detail: format!("ambiguous keyring lookup matched {} entries", items.len()),
        },
        keyring::Error::BadStoreFormat(reason) => CoreError::Vault {
            kind: VaultErrorKind::Corrupted,
            detail: format!("keyring store format error: {reason}"),
        },
        keyring::Error::NoEntry => CoreError::Vault {
            kind,
            detail: "unexpected missing keyring entry".to_owned(),
        },
        other => CoreError::Vault {
            kind,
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
