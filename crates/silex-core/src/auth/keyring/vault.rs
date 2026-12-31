//! 操作系统原生凭据库（OS Keyring）后端实现。
//!
//! 严格遵循安全红线：
//! - 仅使用操作系统原生凭据服务（Windows 凭据管理器 / macOS Keychain / Linux Secret Service），
//!   严禁回退到任何明文磁盘文件；
//! - 针对 Windows Credential Manager 单条 `CredentialBlob` 的 2560 字节硬上限，
//!   将 `access_token`、`refresh_token`、`client_token` 按字段独立分键并按定长分片存储；
//! - 采用 v2 分代两阶段提交与字段级回滚：先写入新分代全部 chunk，再原子式切换各字段 `meta`，
//!   任一步失败均回滚已写变更并尽力清理临时分代，避免新旧分片混合损坏；
//! - 读取与拼接缓冲区通过 `zeroize::Zeroizing` 在离开作用域时自动清零；
//! - 兼容读取历史 v1 元数据与分片，覆写后自动升级为 v2 并尽力清理旧分片。

use std::sync::Arc;

use mc_authkit::SecretToken;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::backend::{KeyringBackend, NativeKeyringBackend};
use super::meta::{ChunkMeta, MAX_CHUNKS_PER_FIELD, SecretField, new_generation, parse_chunk_meta};
use crate::auth::model::{KEYRING_SERVICE_NAME, StoredSecrets};
use crate::auth::vault::CredentialVault;
use crate::error::{CoreError, Result, VaultErrorKind};

/// 单个 Keyring 条目的默认最大分片字节数（Windows 凭据管理器上限 2560 字节，取 1024 保留安全余量）。
pub(crate) const DEFAULT_MAX_CHUNK_BYTES: usize = 1024;

/// 单个字段在两阶段提交中的写入计划与回滚快照。
struct FieldWritePlan<'a> {
    field: SecretField,
    old_meta_raw: Option<Vec<u8>>,
    old_meta: Option<ChunkMeta>,
    new_meta: Option<ChunkMeta>,
    token: Option<&'a SecretToken>,
}

/// 基于操作系统原生凭据服务的 [`CredentialVault`] 实现。
///
/// 使用固定服务名 [`KEYRING_SERVICE_NAME`]（`org.silexmc.SilexLauncher`），
/// 并通过“分字段 + 分代定长分片”机制规避 Windows 凭据管理器 2560 字节单条上限。
#[derive(Clone)]
pub(crate) struct OsKeyringVault {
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
    pub(crate) fn new() -> Self {
        Self {
            service_name: KEYRING_SERVICE_NAME.to_owned(),
            max_chunk_bytes: DEFAULT_MAX_CHUNK_BYTES,
            backend: Arc::new(NativeKeyringBackend),
        }
    }

    /// 检查当前运行环境的操作系统凭据服务是否已初始化可用。
    #[cfg(test)]
    pub(crate) fn check_availability(&self) -> Result<()> {
        self.backend.check_availability()
    }

    /// 预检各字段分片上限并读取旧 `meta` 快照（不读取明文分片）。
    fn build_write_plans<'a>(
        &self,
        record_id: Uuid,
        secrets: &'a StoredSecrets,
    ) -> Result<Vec<FieldWritePlan<'a>>> {
        let fields = [
            (SecretField::Access, secrets.access_token.as_ref()),
            (SecretField::Refresh, secrets.refresh_token.as_ref()),
            (SecretField::Client, secrets.client_token.as_ref()),
        ];

        let mut plans = Vec::with_capacity(fields.len());
        for (field, token) in fields {
            let new_meta = if let Some(secret) = token {
                let count = secret.expose_secret().len().div_ceil(self.max_chunk_bytes);
                if count > MAX_CHUNKS_PER_FIELD {
                    let name = field.as_str();
                    return Err(CoreError::Vault {
                        kind: VaultErrorKind::Write,
                        detail: format!(
                            "secret field '{name}' exceeded maximum chunk limit ({MAX_CHUNKS_PER_FIELD})"
                        ),
                    });
                }
                Some(ChunkMeta::V2 {
                    generation: new_generation(),
                    count,
                })
            } else {
                None
            };

            let (old_meta_raw, old_meta) = self.read_meta_lenient(record_id, field)?;
            plans.push(FieldWritePlan {
                field,
                old_meta_raw,
                old_meta,
                new_meta,
                token,
            });
        }
        Ok(plans)
    }

    /// 写入全部新分代 chunk；若任意分片失败则尽力清理已写入的新分代 chunk。
    fn write_new_generation_chunks(
        &self,
        record_id: Uuid,
        plans: &[FieldWritePlan<'_>],
    ) -> Result<Vec<String>> {
        let mut written_keys = Vec::new();
        for plan in plans {
            let (Some(secret), Some(meta)) = (plan.token, &plan.new_meta) else {
                continue;
            };
            for (index, chunk) in secret
                .expose_secret()
                .as_bytes()
                .chunks(self.max_chunk_bytes)
                .enumerate()
            {
                let key = meta.chunk_key(record_id, plan.field, index);
                if let Err(err) = self.backend.set_secret(&self.service_name, &key, chunk) {
                    self.cleanup_keys_best_effort(record_id, &written_keys);
                    return Err(err);
                }
                written_keys.push(key);
            }
        }
        Ok(written_keys)
    }

    /// 依次提交各字段的 `meta`；若第 `idx` 个字段失败，则尽力回滚已修改的 `meta` 并清理新分代 chunk。
    fn commit_metas(
        &self,
        record_id: Uuid,
        plans: &[FieldWritePlan<'_>],
        written_keys: &[String],
    ) -> Result<()> {
        for (idx, plan) in plans.iter().enumerate() {
            let meta_key = plan.field.meta_key(record_id);
            let result = match &plan.new_meta {
                Some(meta) => self.backend.set_secret(
                    &self.service_name,
                    &meta_key,
                    meta.format_value().as_bytes(),
                ),
                None => self.backend.delete_secret(&self.service_name, &meta_key),
            };

            if let Err(err) = result {
                for prev in plans[..idx].iter().rev() {
                    self.restore_meta_best_effort(record_id, prev);
                }
                self.cleanup_keys_best_effort(record_id, written_keys);
                return Err(err);
            }
        }
        Ok(())
    }

    /// 恢复单个字段的旧 `meta` 原始字节（原本不存在则删除）；失败仅记警告。
    fn restore_meta_best_effort(&self, record_id: Uuid, plan: &FieldWritePlan<'_>) {
        let meta_key = plan.field.meta_key(record_id);
        let result = match &plan.old_meta_raw {
            Some(old_bytes) => self
                .backend
                .set_secret(&self.service_name, &meta_key, old_bytes),
            None => self.backend.delete_secret(&self.service_name, &meta_key),
        };
        if let Err(err) = result {
            tracing::warn!(
                %record_id,
                field = plan.field.as_str(),
                error = %err,
                "Keyring 事务回滚时恢复字段元数据失败"
            );
        }
    }

    /// 尽力清理指定键名列表；失败仅记警告，不掩盖主错误或已提交成功结果。
    fn cleanup_keys_best_effort(&self, record_id: Uuid, keys: &[String]) {
        for key in keys {
            if let Err(err) = self.backend.delete_secret(&self.service_name, key) {
                tracing::warn!(
                    %record_id,
                    error = %err,
                    "Keyring 尽力清理分片失败"
                );
            }
        }
    }

    /// 在全部 `meta` 提交成功后，尽力清理各字段的旧分代 chunk（兼容 v1 与旧 v2）。
    fn cleanup_old_chunks_best_effort(&self, record_id: Uuid, plans: &[FieldWritePlan<'_>]) {
        let mut stale_keys = Vec::new();
        for plan in plans {
            let Some(old_meta) = &plan.old_meta else {
                continue;
            };
            for index in 0..old_meta.count() {
                stale_keys.push(old_meta.chunk_key(record_id, plan.field, index));
            }
        }
        self.cleanup_keys_best_effort(record_id, &stale_keys);
    }

    /// 读取并重组单个令牌字段的分片；条目不存在时返回 `Ok(None)`。
    fn load_field(&self, record_id: Uuid, field: SecretField) -> Result<Option<SecretToken>> {
        let meta_key = field.meta_key(record_id);
        let Some(meta_bytes) = self.backend.get_secret(&self.service_name, &meta_key)? else {
            return Ok(None);
        };

        let meta = parse_chunk_meta(&meta_bytes, field)?;
        let chunk_count = meta.count();
        if chunk_count == 0 {
            return Ok(Some(SecretToken::new(String::new())));
        }

        let name = field.as_str();
        let mut assembled = Zeroizing::new(Vec::with_capacity(
            chunk_count.saturating_mul(self.max_chunk_bytes),
        ));
        for index in 0..chunk_count {
            let key = meta.chunk_key(record_id, field, index);
            let Some(raw_chunk) = self.backend.get_secret(&self.service_name, &key)? else {
                let detail =
                    format!("missing chunk {index} of {chunk_count} for secret field '{name}'");
                return Err(CoreError::Vault {
                    kind: VaultErrorKind::Corrupted,
                    detail,
                });
            };
            let chunk = Zeroizing::new(raw_chunk);
            assembled.extend_from_slice(&chunk);
        }

        // 通过借用校验后再拷贝为 String，确保 assembled 在任何退出路径均由 Zeroizing 清零。
        let text = std::str::from_utf8(&assembled)
            .map_err(|_| CoreError::Vault {
                kind: VaultErrorKind::Corrupted,
                detail: format!("assembled secret field '{name}' is not valid UTF-8"),
            })?
            .to_owned();
        Ok(Some(SecretToken::new(text)))
    }

    /// 删除单个令牌字段的元数据与全部分片（兼容 v1 与 v2）。
    fn delete_field(&self, record_id: Uuid, field: SecretField) -> Result<()> {
        let meta_key = field.meta_key(record_id);
        let (_, old_meta) = self.read_meta_lenient(record_id, field)?;
        if let Some(meta) = old_meta {
            for index in 0..meta.count() {
                let key = meta.chunk_key(record_id, field, index);
                self.backend.delete_secret(&self.service_name, &key)?;
            }
        }
        self.backend.delete_secret(&self.service_name, &meta_key)
    }

    /// 读取旧 `meta` 原始字节并宽松解析；底层不可用错误透传，格式损坏仅返回 `None` 供清理。
    fn read_meta_lenient(
        &self,
        record_id: Uuid,
        field: SecretField,
    ) -> Result<(Option<Vec<u8>>, Option<ChunkMeta>)> {
        let meta_key = field.meta_key(record_id);
        let Some(meta_bytes) = self.backend.get_secret(&self.service_name, &meta_key)? else {
            return Ok((None, None));
        };
        let parsed = parse_chunk_meta(&meta_bytes, field).ok();
        Ok((Some(meta_bytes), parsed))
    }
}

impl CredentialVault for OsKeyringVault {
    fn store(&self, record_id: Uuid, secrets: &StoredSecrets) -> Result<()> {
        let plans = self.build_write_plans(record_id, secrets)?;
        let written_keys = self.write_new_generation_chunks(record_id, &plans)?;
        self.commit_metas(record_id, &plans, &written_keys)?;
        self.cleanup_old_chunks_best_effort(record_id, &plans);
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

#[cfg(test)]
#[path = "../../../tests/unit/auth/keyring/vault.rs"]
mod tests;
