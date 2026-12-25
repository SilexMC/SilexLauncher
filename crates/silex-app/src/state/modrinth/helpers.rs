//! Modrinth 社区资源检索筛选、版本分组、分页与展示格式化纯函数。

use std::collections::{HashMap, HashSet};

use silex_content::modrinth::{DependencyType, InstallTarget, ProjectType, ProjectVersion};
use silex_content::store::ResourceKind;
use silex_core::minecraft::{VersionManifest, VersionType};

/// 预设兜底 Minecraft 游戏版本筛选列表。
const CURATED_MC_VERSIONS: &[&str] = &[
    "1.21.4", "1.21.1", "1.20.4", "1.20.1", "1.19.4", "1.19.2", "1.18.2", "1.16.5", "1.12.2",
];

/// 按主 Minecraft 版本聚合后的项目版本分组。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VersionMcGroup {
    /// 主 Minecraft 版本号（空字符串表示未标注游戏版本）。
    pub(crate) mc_version: String,
    /// 该分组下按原始顺序保留的项目版本列表。
    pub(crate) versions: Vec<ProjectVersion>,
}

/// 搜索结果分页摘要信息。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PaginationInfo {
    /// 当前页起始条目序号（1-indexed，空结果时为 0）。
    pub(crate) start: u32,
    /// 当前页结束条目序号（1-indexed，空结果时为 0）。
    pub(crate) end: u32,
    /// 总命中条目数。
    pub(crate) total: u32,
    /// 当前页码（1-indexed）。
    pub(crate) page: u32,
    /// 总页数（至少为 1）。
    pub(crate) total_pages: u32,
    /// 是否存在上一页。
    pub(crate) has_prev: bool,
    /// 是否存在下一页。
    pub(crate) has_next: bool,
}

/// 社区筛选标签选项（API 参数值 + 双语键名）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FilterOption {
    /// Modrinth API 传入的小写标识符。
    pub(crate) value: &'static str,
    /// 对应 `zh-CN.yml` / `en-US.yml` 的本地化键路径。
    pub(crate) i18n_key: &'static str,
}

const MOD_LOADERS: &[FilterOption] = &[
    FilterOption {
        value: "fabric",
        i18n_key: "downloads.mr_loader_fabric",
    },
    FilterOption {
        value: "neoforge",
        i18n_key: "downloads.mr_loader_neoforge",
    },
    FilterOption {
        value: "forge",
        i18n_key: "downloads.mr_loader_forge",
    },
    FilterOption {
        value: "quilt",
        i18n_key: "downloads.mr_loader_quilt",
    },
];

const SHADER_LOADERS: &[FilterOption] = &[
    FilterOption {
        value: "iris",
        i18n_key: "downloads.mr_loader_iris",
    },
    FilterOption {
        value: "optifine",
        i18n_key: "downloads.mr_loader_optifine",
    },
];

const DATAPACK_LOADERS: &[FilterOption] = &[FilterOption {
    value: "datapack",
    i18n_key: "downloads.mr_loader_datapack",
}];

const MOD_CATEGORIES: &[FilterOption] = &[
    FilterOption {
        value: "optimization",
        i18n_key: "downloads.mr_cat_optimization",
    },
    FilterOption {
        value: "technology",
        i18n_key: "downloads.mr_cat_technology",
    },
    FilterOption {
        value: "magic",
        i18n_key: "downloads.mr_cat_magic",
    },
    FilterOption {
        value: "adventure",
        i18n_key: "downloads.mr_cat_adventure",
    },
    FilterOption {
        value: "utility",
        i18n_key: "downloads.mr_cat_utility",
    },
    FilterOption {
        value: "library",
        i18n_key: "downloads.mr_cat_library",
    },
    FilterOption {
        value: "decoration",
        i18n_key: "downloads.mr_cat_decoration",
    },
];

const MODPACK_CATEGORIES: &[FilterOption] = &[
    FilterOption {
        value: "optimization",
        i18n_key: "downloads.mr_cat_optimization",
    },
    FilterOption {
        value: "adventure",
        i18n_key: "downloads.mr_cat_adventure",
    },
    FilterOption {
        value: "technology",
        i18n_key: "downloads.mr_cat_technology",
    },
    FilterOption {
        value: "magic",
        i18n_key: "downloads.mr_cat_magic",
    },
    FilterOption {
        value: "kitchen-sink",
        i18n_key: "downloads.mr_cat_kitchen_sink",
    },
    FilterOption {
        value: "lightweight",
        i18n_key: "downloads.mr_cat_lightweight",
    },
];

const DATAPACK_CATEGORIES: &[FilterOption] = &[
    FilterOption {
        value: "adventure",
        i18n_key: "downloads.mr_cat_adventure",
    },
    FilterOption {
        value: "worldgen",
        i18n_key: "downloads.mr_cat_worldgen",
    },
    FilterOption {
        value: "mechanics",
        i18n_key: "downloads.mr_cat_mechanics",
    },
    FilterOption {
        value: "utility",
        i18n_key: "downloads.mr_cat_utility",
    },
    FilterOption {
        value: "magic",
        i18n_key: "downloads.mr_cat_magic",
    },
];

const RESOURCEPACK_CATEGORIES: &[FilterOption] = &[
    FilterOption {
        value: "realistic",
        i18n_key: "downloads.mr_cat_realistic",
    },
    FilterOption {
        value: "simplistic",
        i18n_key: "downloads.mr_cat_simplistic",
    },
    FilterOption {
        value: "vanilla-like",
        i18n_key: "downloads.mr_cat_vanilla_like",
    },
    FilterOption {
        value: "tweaks",
        i18n_key: "downloads.mr_cat_tweaks",
    },
    FilterOption {
        value: "combat",
        i18n_key: "downloads.mr_cat_combat",
    },
    FilterOption {
        value: "utility",
        i18n_key: "downloads.mr_cat_utility",
    },
];

const SHADER_CATEGORIES: &[FilterOption] = &[
    FilterOption {
        value: "realistic",
        i18n_key: "downloads.mr_cat_realistic",
    },
    FilterOption {
        value: "vanilla-like",
        i18n_key: "downloads.mr_cat_vanilla_like",
    },
    FilterOption {
        value: "fantasy",
        i18n_key: "downloads.mr_cat_fantasy",
    },
    FilterOption {
        value: "semi-realistic",
        i18n_key: "downloads.mr_cat_semi_realistic",
    },
    FilterOption {
        value: "potato",
        i18n_key: "downloads.mr_cat_potato",
    },
    FilterOption {
        value: "high",
        i18n_key: "downloads.mr_cat_high",
    },
];

/// 按项目类型返回可用的加载器筛选项。
pub(crate) const fn loader_options_for(project_type: ProjectType) -> &'static [FilterOption] {
    match project_type {
        ProjectType::Mod | ProjectType::Modpack => MOD_LOADERS,
        ProjectType::Shader => SHADER_LOADERS,
        ProjectType::DataPack => DATAPACK_LOADERS,
        ProjectType::ResourcePack | ProjectType::Unknown => &[],
    }
}

/// 按项目类型返回可用的分类标签筛选项。
pub(crate) const fn category_options_for(project_type: ProjectType) -> &'static [FilterOption] {
    match project_type {
        ProjectType::Mod => MOD_CATEGORIES,
        ProjectType::Modpack => MODPACK_CATEGORIES,
        ProjectType::DataPack => DATAPACK_CATEGORIES,
        ProjectType::ResourcePack => RESOURCEPACK_CATEGORIES,
        ProjectType::Shader => SHADER_CATEGORIES,
        ProjectType::Unknown => &[],
    }
}

/// 合并原版清单最新正式版与常用版本，生成去重且有序的 MC 版本筛选列表。
pub(crate) fn available_mc_versions(manifest: Option<&VersionManifest>) -> Vec<String> {
    let mut out = Vec::with_capacity(9);
    let mut seen = HashSet::new();
    if let Some(m) = manifest {
        for entry in m
            .versions
            .iter()
            .filter(|v| v.version_type == VersionType::Release)
            .take(3)
        {
            if seen.insert(entry.id.clone()) {
                out.push(entry.id.clone());
            }
        }
    }
    for &ver in CURATED_MC_VERSIONS {
        if out.len() >= 9 {
            break;
        }
        if seen.insert(ver.to_owned()) {
            out.push(ver.to_owned());
        }
    }
    out
}

/// 按每个版本的首个游戏版本进行分组，并保持首次出现的顺序。
pub(crate) fn group_versions_by_mc(versions: &[ProjectVersion]) -> Vec<VersionMcGroup> {
    let mut groups: Vec<VersionMcGroup> = Vec::new();
    let mut index_by_key: HashMap<String, usize> = HashMap::new();

    for ver in versions {
        let key = ver
            .game_versions
            .first()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or("")
            .to_owned();
        if let Some(&idx) = index_by_key.get(&key) {
            groups[idx].versions.push(ver.clone());
        } else {
            let idx = groups.len();
            index_by_key.insert(key.clone(), idx);
            groups.push(VersionMcGroup {
                mc_version: key,
                versions: vec![ver.clone()],
            });
        }
    }

    groups
}

/// 统计指定版本中 `required` 级别前置依赖的数量。
pub(crate) fn required_dependency_count(version: &ProjectVersion) -> usize {
    version
        .dependencies
        .iter()
        .filter(|dep| dep.dependency_type == DependencyType::Required)
        .count()
}

/// 计算分页区间与上下页可用状态。
pub(crate) fn compute_pagination(
    offset: u32,
    limit: u32,
    total_hits: u32,
    current_len: usize,
) -> PaginationInfo {
    let safe_limit = limit.max(1);
    let total_pages = if total_hits == 0 {
        1
    } else {
        total_hits.div_ceil(safe_limit)
    };
    let page = (offset / safe_limit).saturating_add(1).min(total_pages);

    if total_hits == 0 || current_len == 0 {
        return PaginationInfo {
            start: 0,
            end: 0,
            total: total_hits,
            page,
            total_pages,
            has_prev: offset > 0,
            has_next: false,
        };
    }

    let len_u32 = u32::try_from(current_len).unwrap_or(u32::MAX);
    let start = offset.saturating_add(1);
    let end = offset.saturating_add(len_u32).min(total_hits);
    PaginationInfo {
        start,
        end,
        total: total_hits,
        page,
        total_pages,
        has_prev: offset > 0,
        has_next: offset.saturating_add(len_u32) < total_hits,
    }
}

/// 将下载量/关注数格式化为紧凑计数（如 `1.2K` / `3.4M`）。
pub(crate) fn format_compact_count(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}K", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}

/// 将字节大小格式化为可读文本（`B` / `KB` / `MB` / `GB`）。
pub(crate) fn format_file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;

    let size = bytes as f64;
    if size >= GB {
        format!("{:.2} GB", size / GB)
    } else if size >= MB {
        format!("{:.1} MB", size / MB)
    } else if size >= KB {
        format!("{:.0} KB", size / KB)
    } else {
        format!("{bytes} B")
    }
}

/// 根据项目类型与选定实例/存档构造 [`InstallTarget`]。
pub(crate) fn build_install_target(
    project_type: ProjectType,
    instance_id: &str,
    world_folder: Option<&str>,
) -> Option<InstallTarget> {
    let inst = instance_id.trim();
    if inst.is_empty() {
        return None;
    }
    match project_type {
        ProjectType::Mod => Some(InstallTarget::InstanceDir {
            instance_id: inst.to_owned(),
            kind: ResourceKind::Mod,
        }),
        ProjectType::ResourcePack => Some(InstallTarget::InstanceDir {
            instance_id: inst.to_owned(),
            kind: ResourceKind::ResourcePack,
        }),
        ProjectType::Shader => Some(InstallTarget::InstanceDir {
            instance_id: inst.to_owned(),
            kind: ResourceKind::ShaderPack,
        }),
        ProjectType::DataPack => {
            let world = world_folder.map(str::trim).filter(|w| !w.is_empty())?;
            Some(InstallTarget::WorldDataPack {
                instance_id: inst.to_owned(),
                world_folder: world.to_owned(),
            })
        }
        ProjectType::Modpack | ProjectType::Unknown => None,
    }
}
