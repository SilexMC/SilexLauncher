//! `ResourceManager` 请求参数、展示视图与操作报告类型定义。

use std::path::PathBuf;

use silex_core::instance::{InstanceRecord, LoaderSpec};

use crate::store::model::{IndexedBlob, InstanceResourceRef};

/// 单个实例资源的合并展示视图（引用记录 + 全局元数据）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceResourceView {
    /// 实例与 blob 之间的引用记录。
    pub reference: InstanceResourceRef,
    /// 关联的全局 blob 索引与解析元数据（若索引存在）。
    pub blob: Option<IndexedBlob>,
}

/// 实例资源目录扫描与自动纳管报告。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncInstanceReport {
    /// 本次在实例目录中扫描到的资源文件总数。
    pub scanned_files: usize,
    /// 新写入全局 `blobs/` 并建立硬链接的资源数。
    pub ingested_new: usize,
    /// 全局库已有同内容、已原地替换为硬链接去重的资源数。
    pub deduplicated: usize,
    /// 已在索引中且保持有效链接、无需重复替换的资源数。
    pub already_linked: usize,
    /// 因磁盘文件已消失而从索引清理的陈旧引用数。
    pub removed_stale: usize,
    /// 跨卷或不支持硬链接而降级复制的资源数。
    pub copied_fallback: usize,
}

/// 基于硬链接快速复制实例的请求参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateInstanceRequest {
    /// 新实例显示名称。
    pub new_name: String,
    /// 可选显式指定新实例稳定 ID。
    pub custom_id: Option<String>,
    /// 是否一并复制单人存档目录 `saves/`（默认 `false`）。
    pub include_saves: bool,
}

impl DuplicateInstanceRequest {
    /// 构造默认不复制存档的快速复制请求。
    pub fn new(new_name: impl Into<String>) -> Self {
        Self {
            new_name: new_name.into(),
            custom_id: None,
            include_saves: false,
        }
    }

    /// 指定是否一并复制 `saves/` 存档目录。
    pub fn with_saves(mut self, include_saves: bool) -> Self {
        self.include_saves = include_saves;
        self
    }
}

/// 快速复制实例的执行报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateInstanceReport {
    /// 新创建的独立实例记录。
    pub instance: InstanceRecord,
    /// 通过硬链接复用的资源数。
    pub linked_resources: usize,
    /// 降级为复制的资源数。
    pub copied_fallback_resources: usize,
    /// 复制的实例独占配置文件数。
    pub copied_exclusive_files: usize,
}

/// 外部目录结构自动识别结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalLayoutKind {
    /// 标准 `.minecraft` 根目录（含 `versions/`）。
    StandardMinecraft,
    /// PCL / HMCL 风格单版本隔离目录（含 `<dir_name>.json` 或唯一版本 JSON）。
    PclOrHmclVersionDir,
    /// MultiMC / Prism Launcher 实例目录（含 `mmc-pack.json`）。
    MultiMcOrPrism,
    /// Modrinth App 实例目录（含 `profile.json`）。
    ModrinthApp,
    /// 通用游戏工作目录。
    GenericDirectory,
}

/// 从外部游戏目录探测到的单个可导入版本/实例候选。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalVersionCandidate {
    /// 候选标识（版本目录名或实例目录名，用于多版本选择与稳定定位）。
    pub id: String,
    /// 建议的新实例显示名称。
    pub suggested_name: String,
    /// 识别出的 Minecraft 原版版本号（例如 `1.21.1`）。
    pub mc_version: String,
    /// 识别出的 Mod Loader 规格（原版为 `LoaderSpec::vanilla()`）。
    pub loader: LoaderSpec,
    /// 实际应迁入的游戏数据根目录（含 `mods/`、`saves/`、`config/`、`options.txt` 等）。
    pub game_dir: PathBuf,
    /// 探测到的可选自定义图标源文件路径。
    pub icon_path: Option<PathBuf>,
}

/// 外部游戏目录只读探测结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExternalDirProbe {
    /// 唯一可导入目标（单版本目录、MultiMC/Prism、Modrinth App 或仅含 1 个版本的 `.minecraft`）。
    Single {
        /// 识别出的外部目录布局类型。
        layout: ExternalLayoutKind,
        /// 唯一探测候选。
        candidate: ExternalVersionCandidate,
    },
    /// 标准 `.minecraft` 根目录中包含多个有效版本，需由用户选择其一。
    MultipleVersions {
        /// 识别出的外部目录布局类型。
        layout: ExternalLayoutKind,
        /// 可导入的版本候选列表（按 `id` 升序排列）。
        candidates: Vec<ExternalVersionCandidate>,
    },
    /// 无法识别为受支持的外部游戏目录或未找到有效版本元数据。
    Unrecognized,
}

/// 从外部 `.minecraft` / PCL / HMCL / MultiMC / Prism / Modrinth 目录导入为方案 A 独立实例的请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportExternalRequest {
    /// 外部游戏数据源目录路径。
    pub source_dir: PathBuf,
    /// 导入后新实例的显示名称。
    pub name: String,
    /// 目标 Minecraft 原版版本号（例如 `1.21.4`）。
    pub mc_version: String,
    /// 可选 Mod Loader 规格（默认原版）。
    pub loader: LoaderSpec,
    /// 可选显式指定新实例稳定 ID。
    pub custom_id: Option<String>,
    /// 是否一并导入单人存档 `saves/`（默认 `true`）。
    pub include_saves: bool,
    /// 可选自定义图标源文件路径（迁入时按实例图标规范复制保存）。
    pub icon_path: Option<PathBuf>,
    /// 可选预设的外部目录布局类型（由只读探测结果透传）。
    pub detected_layout: Option<ExternalLayoutKind>,
}

impl ImportExternalRequest {
    /// 构造默认的外部目录导入请求。
    pub fn new(
        source_dir: impl Into<PathBuf>,
        name: impl Into<String>,
        mc_version: impl Into<String>,
    ) -> Self {
        Self {
            source_dir: source_dir.into(),
            name: name.into(),
            mc_version: mc_version.into(),
            loader: LoaderSpec::vanilla(),
            custom_id: None,
            include_saves: true,
            icon_path: None,
            detected_layout: None,
        }
    }

    /// 指定 Mod Loader 规格。
    pub fn with_loader(mut self, loader: LoaderSpec) -> Self {
        self.loader = loader;
        self
    }

    /// 指定是否导入 `saves/` 存档目录。
    pub fn with_saves(mut self, include_saves: bool) -> Self {
        self.include_saves = include_saves;
        self
    }

    /// 指定可选自定义图标源文件路径。
    pub fn with_icon_path(mut self, icon_path: Option<PathBuf>) -> Self {
        self.icon_path = icon_path;
        self
    }

    /// 指定已识别的外部目录布局类型。
    pub fn with_detected_layout(mut self, layout: ExternalLayoutKind) -> Self {
        self.detected_layout = Some(layout);
        self
    }
}

/// 导入外部目录的执行报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportExternalReport {
    /// 新创建的独立实例记录。
    pub instance: InstanceRecord,
    /// 识别出的源目录布局类型。
    pub detected_layout: ExternalLayoutKind,
    /// 新纳管进全局资源库的资源数。
    pub ingested_new: usize,
    /// 命中全局资源库去重并硬链接的资源数。
    pub deduplicated: usize,
    /// 降级为复制的资源数。
    pub copied_fallback: usize,
    /// 复制到新实例的独占文件数量。
    pub copied_exclusive_files: usize,
}

/// 全局内容寻址资源库（`resources/blobs/`）占用与孤儿统计。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryStorageStats {
    /// 磁盘上分桶仓库内的 blob 文件总数。
    pub total_blobs: usize,
    /// 磁盘上所有 blob 累计字节数。
    pub total_bytes: u64,
    /// 当前被至少一个实例或活跃快照引用的 blob 数量。
    pub referenced_blobs: usize,
    /// 仅被活跃回滚快照保护（当前无活跃实例直接引用）的 blob 数量。
    pub snapshot_only_blobs: usize,
    /// 仅被活跃回滚快照保护的 blob 累计字节数。
    pub snapshot_only_bytes: u64,
    /// 未被任何实例或活跃快照引用的孤儿 blob 数量。
    pub orphan_blobs: usize,
    /// 孤儿 blob 可回收字节数。
    pub orphan_bytes: u64,
}

/// 实例级一键回滚执行报告。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RollbackReport {
    /// 执行回滚的目标快照 ID。
    pub snapshot_id: String,
    /// 从 CAS 重新硬链接恢复的资源条目数。
    pub restored: usize,
    /// 回滚过程中移除的更新后新增/变更条目数。
    pub removed: usize,
    /// 已与快照一致无需重复链接的条目数。
    pub unchanged: usize,
}
