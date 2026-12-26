//! Modrinth 社区资源检索静态筛选维度常量表（游戏版本 / 加载器 / 分类标签）。

use silex_content::modrinth::ProjectType;

/// 预设兜底 Minecraft 游戏版本筛选列表。
pub(crate) const CURATED_MC_VERSIONS: &[&str] = &[
    "1.21.4", "1.21.1", "1.20.4", "1.20.1", "1.19.4", "1.19.2", "1.18.2", "1.16.5", "1.12.2",
];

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
