//! Modrinth 安装器、依赖解析与批量更新的公共模型定义。

use crate::modrinth::model::{ProjectVersion, VersionFile};
use crate::store::manager::validate_file_name;
use crate::store::model::{IndexedBlob, InstanceResourceRef, ResourceKind};

/// 资源安装目标位置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallTarget {
    /// 挂载至指定独立实例的标准资源子目录（`mods/`、`resourcepacks/` 或 `shaderpacks/`）。
    InstanceDir {
        /// 目标独立实例稳定 ID。
        instance_id: String,
        /// 目标资源类别。
        kind: ResourceKind,
    },
    /// 挂载至指定实例的某个单人存档数据包目录（`saves/<world_folder>/datapacks/`）。
    WorldDataPack {
        /// 目标独立实例稳定 ID。
        instance_id: String,
        /// 单人存档目录名（单段安全目录名）。
        world_folder: String,
    },
}

impl InstallTarget {
    /// 返回目标所属独立实例稳定 ID。
    pub fn instance_id(&self) -> &str {
        match self {
            Self::InstanceDir { instance_id, .. } | Self::WorldDataPack { instance_id, .. } => {
                instance_id
            }
        }
    }

    /// 返回目标资源类别。
    pub const fn resource_kind(&self) -> ResourceKind {
        match self {
            Self::InstanceDir { kind, .. } => *kind,
            Self::WorldDataPack { .. } => ResourceKind::DataPack,
        }
    }

    /// 校验目标路径安全性并计算挂载文件名对应的实例相对路径。
    pub(crate) fn relative_path_for_file(&self, file_name: &str) -> crate::error::Result<String> {
        validate_file_name(file_name)?;
        match self {
            Self::InstanceDir { kind, .. } => {
                let subdir = kind.instance_subdir().ok_or_else(|| {
                    crate::error::ContentError::InvalidMetadata {
                        detail: format!("resource kind {kind} has no instance root subdir"),
                    }
                })?;
                Ok(format!("{subdir}/{file_name}"))
            }
            Self::WorldDataPack { world_folder, .. } => {
                validate_file_name(world_folder)?;
                Ok(format!("saves/{world_folder}/datapacks/{file_name}"))
            }
        }
    }
}

/// Modrinth 资源安装选项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModrinthInstallOptions {
    /// 可选目标 Minecraft 游戏版本号（用于解析未指定 `version_id` 的前置依赖）。
    pub game_version: Option<String>,
    /// 可选目标加载器（如 `fabric`、`neoforge`、`forge`）。
    pub loader: Option<String>,
    /// 是否自动递归解析并安装 `required` 前置依赖（默认 `true`）。
    pub resolve_required_dependencies: bool,
    /// 检查目标实例已有依赖时，是否对缺少 Modrinth 映射的本地文件按 SHA-512 在线反查（默认 `true`）。
    pub lookup_existing_hashes_online: bool,
    /// 可选主资源自定义落盘文件名（为空时沿用 Modrinth 原始文件名）。
    pub root_file_name: Option<String>,
}

impl Default for ModrinthInstallOptions {
    fn default() -> Self {
        Self {
            game_version: None,
            loader: None,
            resolve_required_dependencies: true,
            lookup_existing_hashes_online: true,
            root_file_name: None,
        }
    }
}

/// 前置依赖解析计划。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyPlan {
    /// 根目标版本。
    pub root: ProjectVersion,
    /// 按安装顺序（最底层依赖在前）排列的待安装前置依赖版本列表。
    pub dependencies: Vec<ProjectVersion>,
    /// 因目标实例已存在而自动跳过的项目 ID 列表。
    pub skipped_existing_projects: Vec<String>,
}

/// 单个已完成安装的 Modrinth 资源结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledModrinthItem {
    /// Modrinth 项目 ID。
    pub project_id: String,
    /// Modrinth 版本 ID。
    pub version_id: String,
    /// 落盘挂载文件名。
    pub file_name: String,
    /// 登记到 `index.db` 的实例资源引用。
    pub reference: InstanceResourceRef,
    /// 是否直接命中全局 `blobs/` 去重（跳过下载）。
    pub deduplicated: bool,
    /// 是否作为前置依赖自动安装。
    pub is_dependency: bool,
}

/// Modrinth 资源安装全流程实时进度事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModrinthInstallProgress {
    /// 正在解析该版本所需的 `required` 前置依赖。
    ResolvingDependencies,
    /// 已完成依赖规划，明确本次待安装文件总数与总预期字节数。
    Planned {
        /// 待安装文件总数（含主文件及前置依赖）。
        total_files: usize,
        /// 所有待安装文件的预期总字节数。
        total_bytes: u64,
    },
    /// 开始下载或入库单个文件。
    FileStarted {
        /// 当前处理的文件名。
        file_name: String,
        /// 预期文件总字节数（若服务端提供）。
        total_bytes: Option<u64>,
    },
    /// 当前文件流式下载字节进度更新。
    FileProgress {
        /// 当前正在下载的文件名。
        file_name: String,
        /// 当前文件已下载字节数。
        downloaded_bytes: u64,
        /// 当前文件预期总字节数。
        total_bytes: Option<u64>,
    },
    /// 单个文件已完成下载并硬链接挂载（或命中全局 CAS 去重跳过下载）。
    FileCompleted {
        /// 已完成的文件名。
        file_name: String,
        /// 文件字节数。
        bytes: u64,
        /// 是否命中全局资源库去重（跳过网络下载）。
        deduplicated: bool,
    },
}

/// Modrinth 资源安装完整报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModrinthInstallReport {
    /// 主资源安装结果。
    pub root: InstalledModrinthItem,
    /// 自动解析并安装的前置依赖列表。
    pub dependencies: Vec<InstalledModrinthItem>,
    /// 因实例已存在而跳过的依赖项目 ID 列表。
    pub skipped_existing_projects: Vec<String>,
}

/// 单个可更新的实例资源候选。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceUpdateCandidate {
    /// 当前实例挂载引用。
    pub reference: InstanceResourceRef,
    /// 当前关联的全局 blob 记录。
    pub current_blob: IndexedBlob,
    /// Modrinth 返回的最新兼容版本。
    pub latest_version: ProjectVersion,
    /// 最新版本对应的目标下载文件。
    pub latest_file: VersionFile,
}

/// 单个已完成更新的资源条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdatedResourceItem {
    /// 更新前的实例相对路径。
    pub old_relative_path: String,
    /// 更新后的实例资源引用（指向新 blob，原启用/禁用状态保持不变）。
    pub new_reference: InstanceResourceRef,
    /// Modrinth 项目 ID。
    pub project_id: String,
    /// 新版本 ID。
    pub new_version_id: String,
    /// 新版本文件是否命中全局库去重。
    pub deduplicated: bool,
}

/// 更新前预检发现的单条新增 `required` 前置依赖。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateDependencyRequirement {
    /// 需要新增下载并安装的 Modrinth 前置依赖版本。
    pub version: ProjectVersion,
    /// 触发该前置依赖的待更新 Modrinth 项目 ID 列表（去重）。
    pub required_by_projects: Vec<String>,
    /// 目标资源类别（用于确定挂载子目录，如 `mods/`）。
    pub kind: ResourceKind,
}

/// 批量更新前的必需前置依赖预检计划。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateDependencyPlan {
    /// 本次更新需要新增下载并安装的 `required` 前置依赖（按安装顺序去重）。
    pub missing_dependencies: Vec<UpdateDependencyRequirement>,
    /// 因实例已安装而跳过的依赖项目 ID 列表（去重）。
    pub skipped_existing_projects: Vec<String>,
}

/// 批量检查并更新实例资源的统计报告。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BatchUpdateReport {
    /// 纳入检查的本地资源数。
    pub checked: usize,
    /// 实际完成更新的资源列表。
    pub updated: Vec<UpdatedResourceItem>,
    /// 更新期间自动补装的新增 `required` 前置依赖列表。
    pub installed_dependencies: Vec<InstalledModrinthItem>,
    /// 已是最新无需更新的资源数。
    pub up_to_date: usize,
}
