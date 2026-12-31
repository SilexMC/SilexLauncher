//! Keyring 分片元数据（v1 / v2）与键名编解码工具。
//!
//! v2 格式采用分代键名 `gen:<generation>:chunk:<index>`，
//! 支持写入阶段先落新分代再切换 `meta`，避免覆写中途失败导致新旧分片混合损坏。

use uuid::Uuid;

use crate::error::{CoreError, Result, VaultErrorKind};

/// 单个字段最大允许分片数上限（防止元数据损坏时出现异常循环读取）。
pub(super) const MAX_CHUNKS_PER_FIELD: usize = 256;

/// v1 元数据前缀（历史格式：`v1:<count>`）。
pub(super) const META_V1_PREFIX: &str = "v1:";

/// v2 元数据前缀（分代格式：`v2:<gen>:<count>`）。
pub(super) const META_V2_PREFIX: &str = "v2:";

/// 分键存储的敏感令牌字段标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SecretField {
    /// 访问令牌。
    Access,
    /// 刷新令牌。
    Refresh,
    /// 客户端令牌（Yggdrasil）。
    Client,
}

impl SecretField {
    /// 全部受管令牌字段列表。
    pub(super) const ALL: [Self; 3] = [Self::Access, Self::Refresh, Self::Client];

    /// 返回字段在 Keyring 键名与错误诊断中的稳定标识。
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Access => "access_token",
            Self::Refresh => "refresh_token",
            Self::Client => "client_token",
        }
    }

    /// 生成字段元数据键名：`{record_id}:{field}:meta`。
    pub(super) fn meta_key(self, record_id: Uuid) -> String {
        format!("{record_id}:{}:meta", self.as_str())
    }

    /// 生成 v1 遗留格式的分片键名：`{record_id}:{field}:{index}`。
    pub(super) fn v1_chunk_key(self, record_id: Uuid, index: usize) -> String {
        format!("{record_id}:{}:{index}", self.as_str())
    }

    /// 生成 v2 分代格式的分片键名：`{record_id}:{field}:gen:{gen}:chunk:{index}`。
    pub(super) fn v2_chunk_key(self, record_id: Uuid, generation: &str, index: usize) -> String {
        format!(
            "{record_id}:{}:gen:{generation}:chunk:{index}",
            self.as_str()
        )
    }
}

/// 分片元数据描述（兼容 v1 遗留格式与 v2 分代格式）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ChunkMeta {
    /// 历史 v1 格式：`v1:<count>`。
    V1 { count: usize },
    /// 分代 v2 格式：`v2:<generation>:<count>`。
    V2 { generation: String, count: usize },
}

impl ChunkMeta {
    /// 返回分片总数。
    pub(super) const fn count(&self) -> usize {
        match self {
            Self::V1 { count } | Self::V2 { count, .. } => *count,
        }
    }

    /// 格式化为写入 Keyring `meta` 条目的文本值。
    pub(super) fn format_value(&self) -> String {
        match self {
            Self::V1 { count } => format!("{META_V1_PREFIX}{count}"),
            Self::V2 { generation, count } => format!("{META_V2_PREFIX}{generation}:{count}"),
        }
    }

    /// 按元数据版本生成指定分片索引的 Keyring 键名。
    pub(super) fn chunk_key(&self, record_id: Uuid, field: SecretField, index: usize) -> String {
        match self {
            Self::V1 { .. } => field.v1_chunk_key(record_id, index),
            Self::V2 { generation, .. } => field.v2_chunk_key(record_id, generation, index),
        }
    }
}

/// 生成新的 v2 分代标识（仅含 ASCII 十六进制字符）。
pub(super) fn new_generation() -> String {
    Uuid::new_v4().simple().to_string()
}

/// 解析分片元数据内容，同时兼容 `v2:<gen>:<count>` 与既有 `v1:<count>`。
pub(super) fn parse_chunk_meta(bytes: &[u8], field: SecretField) -> Result<ChunkMeta> {
    let name = field.as_str();
    let err = |msg: &str| CoreError::Vault {
        kind: VaultErrorKind::Corrupted,
        detail: format!("{msg} for field '{name}'"),
    };
    let text = std::str::from_utf8(bytes).map_err(|_| err("corrupted chunk metadata"))?;

    if let Some(rest) = text.strip_prefix(META_V2_PREFIX) {
        let (generation, raw_count) = rest
            .split_once(':')
            .ok_or_else(|| err("invalid v2 chunk metadata format"))?;
        if generation.is_empty()
            || !generation
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(err("invalid chunk generation in metadata"));
        }
        let count = parse_chunk_count(raw_count, field)?;
        return Ok(ChunkMeta::V2 {
            generation: generation.to_owned(),
            count,
        });
    }

    if let Some(raw_count) = text.strip_prefix(META_V1_PREFIX) {
        let count = parse_chunk_count(raw_count, field)?;
        return Ok(ChunkMeta::V1 { count });
    }

    Err(err("unsupported chunk metadata format"))
}

/// 解析并校验分片数量是否未超过安全上限。
fn parse_chunk_count(raw: &str, field: SecretField) -> Result<usize> {
    let name = field.as_str();
    let count = raw.parse::<usize>().map_err(|_| CoreError::Vault {
        kind: VaultErrorKind::Corrupted,
        detail: format!("invalid chunk count in metadata for field '{name}'"),
    })?;
    if count > MAX_CHUNKS_PER_FIELD {
        return Err(CoreError::Vault {
            kind: VaultErrorKind::Corrupted,
            detail: format!("chunk count {count} exceeds safety limit for field '{name}'"),
        });
    }
    Ok(count)
}
