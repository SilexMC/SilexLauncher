//! 权威架构拓扑规则与静态门禁安全阀配置。

/// 生产源码单文件防巨石安全阀（仅防失控超大文件，不干预正常高内聚模块）。
pub(crate) const MAX_SRC_FILE_LINES: usize = 1000;

/// 工作区业务 Crate 列表。
pub(crate) const WORKSPACE_CRATES: &[&str] =
    &["silex-core", "silex-content", "silex-skin", "silex-app"];

/// 允许出现 `unsafe` 的生产源码文件白名单（相对仓库根目录，统一 `/` 分隔）。
pub(crate) const UNSAFE_FILE_ALLOWLIST: &[&str] = &["crates/silex-app/src/shell/tray_windows.rs"];

/// 允许出现 `#[expect(...)]` 的生产源码文件白名单（默认空集，防豁免静默回潮）。
pub(crate) const EXPECT_FILE_ALLOWLIST: &[&str] = &[];

/// 允许直接引用 `std::os::unix::fs::symlink` 的生产源码文件白名单（相对仓库根目录）。
pub(crate) const SYMLINK_FILE_ALLOWLIST: &[&str] = &["crates/silex-core/src/sys/fs.rs"];

/// 允许在 `silex-app` 生产源码中直接引用 `std::fs` 的最小文件白名单（相对仓库根目录）。
pub(crate) const APP_STD_FS_ALLOWLIST: &[&str] = &[
    // 桌面「打开目录」动作在唤起系统文件管理器前确保目标目录存在
    "crates/silex-app/src/app/services.rs",
    // 实例自定义图标选择对话框后的本地文件复制与旧图标清理
    "crates/silex-app/src/features/instances/core/transfer.rs",
    // 日志窗口「导出日志」对话框保存已脱敏日志文本
    "crates/silex-app/src/features/session/logs_store.rs",
];

/// `silex-app` 生产源码中 `.detach()` 调用次数的棘轮上限（只允许减少、禁止超标）。
pub(crate) const APP_MAX_DETACH_COUNT: usize = 84;

/// Crate 级依赖禁令（支持精确匹配或前缀通配 `*`）。
pub(crate) struct CrateDepBan {
    pub(crate) crate_name: &'static str,
    pub(crate) forbidden_deps: &'static [&'static str],
}

/// 4-Crate 硬性依赖边界禁令表。
pub(crate) const CRATE_DEP_BANS: &[CrateDepBan] = &[
    CrateDepBan {
        crate_name: "silex-core",
        forbidden_deps: &["gpui*", "rusqlite", "silex-content", "silex-app"],
    },
    CrateDepBan {
        crate_name: "silex-content",
        forbidden_deps: &["gpui*", "silex-app"],
    },
    CrateDepBan {
        crate_name: "silex-skin",
        forbidden_deps: &[
            "gpui*",
            "tokio*",
            "reqwest",
            "rusqlite",
            "silex-core",
            "silex-content",
            "silex-app",
        ],
    },
    CrateDepBan {
        crate_name: "silex-app",
        forbidden_deps: &["rusqlite", "mc-authkit", "winreg"],
    },
];

/// 单向模块 DAG 边白名单规则。
pub(crate) struct ModuleDagRule {
    /// 规则名称（用于报错定位）。
    pub(crate) name: &'static str,
    /// 所属 crate 源码根目录（相对仓库根）。
    pub(crate) crate_src_dir: &'static str,
    /// 目标模块所在的相对路径前缀（空切片表示顶层模块，例如 `&["features"]` 表示 `crate::features::*`）。
    pub(crate) scope_prefix: &'static [&'static str],
    /// 每个模块允许依赖的同级模块列表（空数组表示出度必须为 0）。
    pub(crate) allowed_edges: &'static [(&'static str, &'static [&'static str])],
}

/// 全仓严格单向 DAG 白名单矩阵。
pub(crate) const MODULE_DAG_RULES: &[ModuleDagRule] = &[
    // silex-app 五层严格单向分层：shell -> features -> app -> ui -> infra
    ModuleDagRule {
        name: "silex-app 5-layer DAG",
        crate_src_dir: "crates/silex-app/src",
        scope_prefix: &[],
        allowed_edges: &[
            ("infra", &[]),
            ("ui", &["infra"]),
            ("app", &["infra", "ui"]),
            ("features", &["infra", "ui", "app"]),
            ("shell", &["infra", "ui", "app", "features"]),
        ],
    },
    // silex-app/src/features 8 切片三层单向 DAG
    ModuleDagRule {
        name: "silex-app features 3-tier DAG",
        crate_src_dir: "crates/silex-app/src",
        scope_prefix: &["features"],
        allowed_edges: &[
            // 底层基础切片（出度为 0）
            ("accounts", &[]),
            ("instances", &[]),
            // 中层能力切片（仅允许依赖底层切片）
            ("wardrobe", &["accounts"]),
            ("session", &["accounts", "instances"]),
            ("community", &["instances"]),
            // 上层聚合切片（可单向组合下层切片）
            ("downloads", &["instances", "session", "community"]),
            (
                "settings",
                &["accounts", "instances", "session", "community", "downloads"],
            ),
            (
                "home",
                &[
                    "accounts",
                    "instances",
                    "session",
                    "community",
                    "downloads",
                    "settings",
                ],
            ),
        ],
    },
    // silex-core 11 域 + error 严格单向 DAG
    ModuleDagRule {
        name: "silex-core 11-domain DAG",
        crate_src_dir: "crates/silex-core/src",
        scope_prefix: &[],
        allowed_edges: &[
            ("error", &[]),
            ("sys", &["error"]),
            ("net", &["error", "sys"]),
            ("java", &["error", "sys", "net"]),
            ("config", &["error", "sys", "net", "java"]),
            ("auth", &["error", "sys", "net", "config"]),
            ("skin", &["error", "sys", "net", "config", "auth"]),
            ("minecraft", &["error", "sys", "net", "config"]),
            ("instance", &["error", "sys", "net", "config", "minecraft"]),
            (
                "loader",
                &[
                    "error",
                    "sys",
                    "net",
                    "java",
                    "config",
                    "minecraft",
                    "instance",
                ],
            ),
            (
                "launch",
                &[
                    "error",
                    "sys",
                    "net",
                    "java",
                    "config",
                    "auth",
                    "skin",
                    "minecraft",
                    "instance",
                    "loader",
                ],
            ),
            ("updater", &["error", "sys", "net", "config"]),
        ],
    },
    // silex-skin 6 域严格单向 DAG
    ModuleDagRule {
        name: "silex-skin 6-domain DAG",
        crate_src_dir: "crates/silex-skin/src",
        scope_prefix: &[],
        allowed_edges: &[
            ("error", &[]),
            ("texture", &["error"]),
            ("model", &["error", "texture"]),
            ("anim", &["error", "model"]),
            ("raster", &["error", "texture", "model", "anim"]),
            ("snapshot", &["error", "texture", "model", "anim", "raster"]),
        ],
    },
    // silex-content 5 域 + error 严格单向 DAG
    ModuleDagRule {
        name: "silex-content 5-domain DAG",
        crate_src_dir: "crates/silex-content/src",
        scope_prefix: &[],
        allowed_edges: &[
            ("error", &[]),
            ("store", &["error"]),
            ("cache", &["error"]),
            ("modrinth", &["error", "store", "cache"]),
            ("mcmod", &["error", "modrinth"]),
            ("modpack", &["error", "store", "modrinth"]),
        ],
    },
];
