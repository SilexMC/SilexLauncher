//! 操作系统原生凭据库（OS Keyring）后端实现。
//!
//! 严格遵循 v0.1 安全红线：
//! - 仅使用操作系统原生凭据服务（Windows 凭据管理器 / macOS Keychain / Linux Secret Service），
//!   严禁回退到任何明文磁盘文件；
//! - 针对 Windows Credential Manager 单条 `CredentialBlob` 的 2560 字节硬上限，
//!   将 `access_token`、`refresh_token`、`client_token` 按字段独立分键并按定长分片存储；
//! - 覆写或删除账号凭据时自动清理全部历史分片与元数据条目，防止孤儿凭据残留。

mod backend;

use std::sync::Arc;

use mc_authkit::SecretToken;
use uuid::Uuid;

use self::backend::{KeyringBackend, NativeKeyringBackend, sanitize_keyring_error};
use super::model::{KEYRING_SERVICE_NAME, StoredSecrets};
use super::vault::CredentialVault;
use crate::error::{CoreError, Result};

/// 单个 Keyring 条目的默认最大分片字节数（Windows 凭据管理器上限 2560 字节，取 1024 保留安全余量）。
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
    fn store_field(&self, id: Uuid, field: SecretField, token: Option<&SecretToken>) -> Result<()> {
        let Some(secret) = token else {
            return self.delete_field(id, field);
        };

        let old_count = self.read_chunk_count_lenient(id, field)?;
        let chunks: Vec<&[u8]> = secret
            .expose_secret()
            .as_bytes()
            .chunks(self.max_chunk_bytes)
            .collect();
        if chunks.len() > MAX_CHUNKS_PER_FIELD {
            let name = field.as_str();
            let detail = format!(
                "secret field '{name}' exceeded maximum chunk limit ({MAX_CHUNKS_PER_FIELD})"
            );
            return Err(CoreError::Vault { detail });
        }

        for (index, chunk) in chunks.iter().enumerate() {
            let key = field.chunk_key(id, index);
            self.backend.set_secret(&self.service_name, &key, chunk)?;
        }

        let meta_value = format!("{META_PREFIX}{}", chunks.len());
        let meta_key = field.meta_key(id);
        self.backend
            .set_secret(&self.service_name, &meta_key, meta_value.as_bytes())?;

        for stale_index in chunks.len()..old_count {
            let key = field.chunk_key(id, stale_index);
            self.backend.delete_secret(&self.service_name, &key)?;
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

        let name = field.as_str();
        let mut assembled = Vec::with_capacity(chunk_count.saturating_mul(self.max_chunk_bytes));
        for index in 0..chunk_count {
            let key = field.chunk_key(record_id, index);
            let Some(chunk) = self.backend.get_secret(&self.service_name, &key)? else {
                let detail =
                    format!("missing chunk {index} of {chunk_count} for secret field '{name}'");
                return Err(CoreError::Vault { detail });
            };
            assembled.extend_from_slice(&chunk);
        }

        let text = String::from_utf8(assembled).map_err(|_| CoreError::Vault {
            detail: format!("assembled secret field '{name}' is not valid UTF-8"),
        })?;
        Ok(Some(SecretToken::new(text)))
    }

    /// 删除单个令牌字段的元数据与全部分片。
    fn delete_field(&self, record_id: Uuid, field: SecretField) -> Result<()> {
        let old_count = self.read_chunk_count_lenient(record_id, field)?;
        for index in 0..old_count {
            let key = field.chunk_key(record_id, index);
            self.backend.delete_secret(&self.service_name, &key)?;
        }
        self.backend
            .delete_secret(&self.service_name, &field.meta_key(record_id))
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
        for (field, token) in [
            (SecretField::Access, secrets.access_token.as_ref()),
            (SecretField::Refresh, secrets.refresh_token.as_ref()),
            (SecretField::Client, secrets.client_token.as_ref()),
        ] {
            self.store_field(record_id, field, token)?;
        }
        Ok(())
    }

    fn load(&self, record_id: Uuid) -> Result<Option<StoredSecrets>> {
        let secrets = StoredSecrets {
            access_token: self.load_field(record_id, SecretField::Access)?,
            refresh_token: self.load_field(record_id, SecretField::Refresh)?,
            client_token: self.load_field(record_id, SecretField::Client)?,
        };
        Ok((!secrets.is_empty()).then_some(secrets))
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
    let name = field.as_str();
    let err = |msg: &str| CoreError::Vault {
        detail: format!("{msg} for field '{name}'"),
    };
    let text = std::str::from_utf8(bytes).map_err(|_| err("corrupted chunk metadata"))?;
    let raw = text
        .strip_prefix(META_PREFIX)
        .ok_or_else(|| err("unsupported chunk metadata format"))?;
    let count = raw
        .parse::<usize>()
        .map_err(|_| err("invalid chunk count in metadata"))?;
    if count > MAX_CHUNKS_PER_FIELD {
        let detail = format!("chunk count {count} exceeds safety limit for field '{name}'");
        return Err(CoreError::Vault { detail });
    }
    Ok(count)
}

#[cfg(test)]
mod tests;
