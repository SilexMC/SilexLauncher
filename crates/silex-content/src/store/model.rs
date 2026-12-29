//! 全局资源库核心领域模型。

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// 单个内容文件的三合一摘要与字节大小。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BlobHashes {
    /// 小写十六进制 SHA-1（40 字符）。
    pub sha1: String,
    /// 小写十六进制 SHA-256（64 字符，CAS 主键）。
    pub sha256: String,
    /// 小写十六进制 SHA-512（128 字符，Modrinth 反查主键）。
    pub sha512: String,
    /// 原始文件字节大小。
    pub size: u64,
}

/// 写入全局内容寻址仓库后的落盘结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredBlob {
    /// 文件三合一摘要与大小。
    pub hashes: BlobHashes,
    /// 该内容在 `resources/blobs/<sha256[0..2]>/<sha256>` 的规范路径。
    pub path: PathBuf,
    /// 若仓库内已存在同内容文件并直接去重复用，则为 `true`。
    pub deduplicated: bool,
}

/// 资源链接到目标实例目录时实际采用的物理方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkMode {
    /// 同卷零额外空间的操作系统硬链接（Windows NTFS / Unix 硬链接）。
    HardLink,
    /// 跨卷或文件系统不支持硬链接时的自动降级复制。
    CopiedFallback,
}

impl LinkMode {
    /// 返回用于数据库持久化与日志记录的稳定枚举字符串。
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::HardLink => "hard_link",
            Self::CopiedFallback => "copied_fallback",
        }
    }

    /// 从持久化字符串解析链接方式，未知值默认回退为 [`Self::CopiedFallback`]。
    pub(crate) fn from_db_str(raw: &str) -> Self {
        match raw {
            "hard_link" => Self::HardLink,
            _ => Self::CopiedFallback,
        }
    }
}

impl fmt::Display for LinkMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 全局资源库托管的内容资产类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    /// 模组（Fabric / NeoForge / Forge / 经典旧版模组）。
    Mod,
    /// 资源包（材质与音效）。
    ResourcePack,
    /// 光影包（Iris / OptiFine 光影）。
    ShaderPack,
    /// 数据包（通常挂载在 `saves/<world>/datapacks`）。
    DataPack,
    /// 未识别或损坏归档的兜底类别。
    Unknown,
}

impl ResourceKind {
    /// 返回用于数据库持久化与筛选的稳定类别字符串。
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Mod => "mod",
            Self::ResourcePack => "resource_pack",
            Self::ShaderPack => "shader_pack",
            Self::DataPack => "data_pack",
            Self::Unknown => "unknown",
        }
    }

    /// 从持久化字符串解析资源类别，未知值回退为 [`Self::Unknown`]。
    pub(crate) fn from_db_str(raw: &str) -> Self {
        match raw {
            "mod" => Self::Mod,
            "resource_pack" => Self::ResourcePack,
            "shader_pack" => Self::ShaderPack,
            "data_pack" => Self::DataPack,
            _ => Self::Unknown,
        }
    }

    /// 返回该资源在独立实例目录下的标准挂载子目录（数据包属于存档级目录，返回 `None`）。
    pub(crate) const fn instance_subdir(self) -> Option<&'static str> {
        match self {
            Self::Mod => Some("mods"),
            Self::ResourcePack => Some("resourcepacks"),
            Self::ShaderPack => Some("shaderpacks"),
            Self::DataPack | Self::Unknown => None,
        }
    }
}

impl fmt::Display for ResourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 孤儿内容垃圾回收（GC）执行报告。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GcReport {
    /// 扫描到的 blob 文件总数。
    pub scanned_blobs: usize,
    /// 实际清理的孤儿 blob 数量。
    pub removed_blobs: usize,
    /// 释放的磁盘字节数。
    pub freed_bytes: u64,
    /// 因仍被索引引用或存在外部硬链接而跳过的数量。
    pub skipped_in_use: usize,
}

/// 从本地模组、资源包、数据包或光影包归档中解析出的结构化元数据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceMetadata {
    /// 识别出的资源类别。
    pub kind: ResourceKind,
    /// 模组 ID 或标准化标识（例如 `sodium`、`create`）。
    pub id: Option<String>,
    /// 展示名称（解析缺失或损坏时自动回退为去除后缀的文件名）。
    pub name: String,
    /// 资源版本号。
    pub version: Option<String>,
    /// 简介描述。
    pub description: Option<String>,
    /// 作者列表。
    pub authors: Vec<String>,
    /// 识别出的加载器标识（如 `"fabric"`、`"neoforge"`、`"forge"`）。
    pub loader: Option<String>,
    /// 归档内嵌图标的相对路径（如 `assets/sodium/icon.png` 或 `pack.png`）。
    pub icon_path: Option<String>,
    /// `pack.mcmeta` 中的 `pack_format` 版本号。
    pub pack_format: Option<i64>,
}

impl ResourceMetadata {
    /// 构造仅包含回退名称的兜底元数据。
    pub fn fallback(kind: ResourceKind, name: impl Into<String>) -> Self {
        Self {
            kind,
            id: None,
            name: name.into(),
            version: None,
            description: None,
            authors: Vec::new(),
            loader: None,
            icon_path: None,
            pack_format: None,
        }
    }
}

/// 持久化在 `index.db` 中的全局资源索引记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexedBlob {
    /// 内容三合一摘要与字节大小。
    pub hashes: BlobHashes,
    /// 从归档解析出的结构化元数据。
    pub metadata: ResourceMetadata,
    /// 可选缓存的 Modrinth 项目 ID。
    pub modrinth_project_id: Option<String>,
    /// 可选缓存的 Modrinth 版本 ID。
    pub modrinth_version_id: Option<String>,
    /// 首次入库时间戳（Unix 秒）。
    pub created_at: i64,
    /// 最近更新时间戳（Unix 秒）。
    pub updated_at: i64,
}

/// 单个独立实例与全局 blob 之间的引用挂载记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceResourceRef {
    /// 所属独立实例的稳定 ID。
    pub instance_id: String,
    /// 相对于实例根目录的规范路径（统一使用 `/` 分隔，如 `mods/sodium.jar`）。
    pub relative_path: String,
    /// 指向 `blobs.sha256` 的小写 64 位十六进制摘要。
    pub blob_sha256: String,
    /// 资源类别。
    pub kind: ResourceKind,
    /// 当前是否处于启用状态（未带 `.disabled` 后缀）。
    pub enabled: bool,
    /// 实际挂载方式（硬链接或跨卷降级复制）。
    pub link_mode: LinkMode,
    /// 最近同步时间戳（Unix 秒）。
    pub updated_at: i64,
}

/// 全局资源库检索条件。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlobSearchQuery {
    /// 可选按资源类别过滤。
    pub kind: Option<ResourceKind>,
    /// 可选按关键词模糊匹配（名称、模组 ID、简介或 SHA-256 前缀）。
    pub keyword: Option<String>,
    /// 可选最大返回条数限制。
    pub limit: Option<usize>,
}

/// 每个实例默认滚动保留的最大快照数量。
pub(crate) const DEFAULT_MAX_SNAPSHOTS_PER_INSTANCE: usize = 3;

/// 创建实例资源快照的触发原因。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotReason {
    /// 批量更新 Modrinth 资源前自动创建。
    BatchUpdate,
    /// 切换资源版本前自动创建。
    VersionSwitch,
    /// 用户手动创建的恢复点。
    Manual,
    /// 其他自定义原因标识（兼容扩展）。
    Custom(String),
}

impl SnapshotReason {
    /// 返回用于数据库持久化与日志记录的稳定枚举字符串。
    pub(crate) fn as_str(&self) -> &str {
        match self {
            Self::BatchUpdate => "batch_update",
            Self::VersionSwitch => "version_switch",
            Self::Manual => "manual",
            Self::Custom(raw) => raw.as_str(),
        }
    }

    /// 从持久化字符串解析快照原因。
    pub(crate) fn from_db_str(raw: &str) -> Self {
        match raw {
            "batch_update" => Self::BatchUpdate,
            "version_switch" => Self::VersionSwitch,
            "manual" => Self::Manual,
            other => Self::Custom(other.to_owned()),
        }
    }
}

impl fmt::Display for SnapshotReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 实例资源快照的元数据摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceSnapshot {
    /// 快照唯一 ID（UUID v4）。
    pub id: String,
    /// 所属独立实例稳定 ID。
    pub instance_id: String,
    /// 创建原因。
    pub reason: SnapshotReason,
    /// 创建时间戳（Unix 秒）。
    pub created_at: i64,
    /// 该快照记录的受管资源条目总数。
    pub resource_count: usize,
}

/// 实例资源快照中单条受管资源记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct InstanceSnapshotEntry {
    /// 相对于实例根目录的规范路径（含 `.disabled` 后缀状态）。
    pub relative_path: String,
    /// 指向 `blobs.sha256` 的小写 64 位十六进制摘要。
    pub blob_sha256: String,
    /// 资源类别。
    pub kind: ResourceKind,
    /// 快照时刻是否处于启用状态。
    pub enabled: bool,
}
