//! `silex-cli loader` 调试子命令：四大 Mod Loader 版本列表查询与安装。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::{Subcommand, ValueEnum};
use silex_content::store::ResourceManager;
use silex_core::config::{AppConfig, ConfigStore, LauncherPaths, StorageLayout};
use silex_core::instance::{InstanceManager, LoaderKind};
use silex_core::java::{JavaDetector, SystemJavaDetector, select_java_for_version};
use silex_core::loader::{
    FabricInstallOptions, ForgeInstallOptions, InstanceBinding, LoaderInstallRequest,
    LoaderService, NeoForgeInstallOptions, OptiFineInstallMode, OptiFineInstallOptions,
};
use silex_core::minecraft::RuleContext;
use silex_core::net::{
    DefaultMirrorProvider, DownloaderConfig, HttpClientOptions, MirrorProvider, build_http_client,
};
use tokio_util::sync::CancellationToken;

/// CLI 可选的 Mod Loader 类型。
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum CliLoaderKind {
    /// Fabric Loader。
    Fabric,
    /// NeoForge Loader。
    Neoforge,
    /// Minecraft Forge Loader。
    Forge,
    /// OptiFine。
    Optifine,
}

impl From<CliLoaderKind> for LoaderKind {
    fn from(value: CliLoaderKind) -> Self {
        match value {
            CliLoaderKind::Fabric => Self::Fabric,
            CliLoaderKind::Neoforge => Self::NeoForge,
            CliLoaderKind::Forge => Self::Forge,
            CliLoaderKind::Optifine => Self::OptiFine,
        }
    }
}

/// `loader` 子命令操作集。
#[derive(Debug, Subcommand)]
pub(crate) enum LoaderAction {
    /// 查询兼容指定 Minecraft 版本的 Mod Loader 列表。
    List {
        /// Loader 类型（fabric / neoforge / forge / optifine）。
        #[arg(value_enum)]
        kind: CliLoaderKind,
        /// 目标 Minecraft 版本号。
        mc_version: String,
        /// 最多展示的版本条数。
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// 安装指定 Mod Loader 并可选绑定至方案 A 独立实例。
    Install {
        /// Loader 类型（fabric / neoforge / forge / optifine）。
        #[arg(value_enum)]
        kind: CliLoaderKind,
        /// 目标 Minecraft 版本号。
        mc_version: String,
        /// Loader 版本号（OptiFine 可传 `HD_U_I7` 或配合 `--optifine-type` 传补丁号）。
        loader_version: String,
        /// 可选覆写方案 A 存储根目录。
        #[arg(long)]
        root: Option<PathBuf>,
        /// 目标独立实例稳定 ID。
        #[arg(long)]
        instance: Option<String>,
        /// 指定执行 Processor / Patcher 的 Java 可执行文件路径。
        #[arg(long)]
        java: Option<PathBuf>,
        /// 自定义输出版本 ID。
        #[arg(long)]
        version_id: Option<String>,
        /// Forge 老版分支后缀。
        #[arg(long)]
        branch: Option<String>,
        /// OptiFine Forge 共存模组模式（需配合 `--instance`）。
        #[arg(long)]
        forge_mod: bool,
        /// OptiFine 类型（如 `HD_U`，指定后 `loader_version` 视为补丁号）。
        #[arg(long)]
        optifine_type: Option<String>,
    },
}

/// 执行 `loader` 子命令。
pub(crate) async fn run(action: LoaderAction) -> silex_content::Result<()> {
    let paths = LauncherPaths::resolve()?;
    let config = load_or_default_config(&paths)?;
    let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
    let mirror: Arc<dyn MirrorProvider> =
        Arc::new(DefaultMirrorProvider::new(config.mirror.clone()));
    let dl_cfg = DownloaderConfig {
        max_concurrency: config.max_concurrent_downloads.max(1),
        ..DownloaderConfig::default()
    };
    let service = LoaderService::new(client, mirror, dl_cfg)?;

    match action {
        LoaderAction::List {
            kind,
            mc_version,
            limit,
        } => run_list(&service, kind, &mc_version, limit).await,
        install @ LoaderAction::Install { .. } => run_install(&service, &config, install).await,
    }
}

async fn run_list(
    service: &LoaderService,
    kind: CliLoaderKind,
    mc_version: &str,
    limit: usize,
) -> silex_content::Result<()> {
    let list = service
        .list_versions(kind.into(), mc_version, CancellationToken::new())
        .await?;
    println!(
        "共查询到 {} 个 {:?} ({}) 版本，展示前 {} 条：",
        list.len(),
        LoaderKind::from(kind),
        mc_version,
        limit
    );
    for item in list.into_iter().take(limit) {
        let tag = if item.recommended {
            "推荐"
        } else if item.is_prerelease {
            "测试"
        } else {
            "常规"
        };
        println!(
            "  {:<22} [{}] {}",
            item.version,
            tag,
            item.detail.unwrap_or_default()
        );
    }
    Ok(())
}

async fn run_install(
    service: &LoaderService,
    config: &AppConfig,
    action: LoaderAction,
) -> silex_content::Result<()> {
    let LoaderAction::Install {
        kind,
        mc_version,
        loader_version,
        root,
        instance,
        java,
        version_id,
        branch,
        forge_mod,
        optifine_type,
    } = action
    else {
        return Ok(());
    };
    let layout = root
        .map(StorageLayout::new)
        .unwrap_or_else(|| config.storage_layout());
    let ctx = InstallRequestArgs {
        layout: &layout,
        instance: instance.as_deref(),
        java,
        version_id,
        branch,
        forge_mod,
        optifine_type,
    };
    let request = build_install_request(kind, mc_version, loader_version, ctx)?;
    let outcome = service
        .install(request, CancellationToken::new(), None)
        .await?;
    println!(
        "安装完成: {:?} {} (MC {})",
        outcome.kind, outcome.loader_version, outcome.mc_version
    );
    if let Some(vid) = &outcome.version_id {
        println!("版本 ID: {vid}");
    }
    if let Some(json_path) = &outcome.version_json_path {
        println!("版本元数据: {}", json_path.display());
    }
    if let Some(mod_path) = &outcome.mod_jar_path {
        println!("Mod JAR: {}", mod_path.display());
        if let Some(inst_id) = instance.as_deref() {
            let sync_report = ResourceManager::open(layout)?.sync_instance(inst_id)?;
            println!(
                "已纳管至全局资源库并硬链接: 新纳管 {} | 去重 {}",
                sync_report.ingested_new, sync_report.deduplicated
            );
        }
    }
    Ok(())
}

struct InstallRequestArgs<'a> {
    layout: &'a StorageLayout,
    instance: Option<&'a str>,
    java: Option<PathBuf>,
    version_id: Option<String>,
    branch: Option<String>,
    forge_mod: bool,
    optifine_type: Option<String>,
}

fn build_install_request(
    kind: CliLoaderKind,
    mc_version: String,
    loader_version: String,
    args: InstallRequestArgs<'_>,
) -> silex_core::Result<LoaderInstallRequest> {
    let rule_ctx = RuleContext::current();
    let binding = args
        .instance
        .map(|id| InstanceBinding::new(args.layout.clone(), id));

    match kind {
        CliLoaderKind::Fabric => {
            let mut opts = FabricInstallOptions::for_storage(args.layout, rule_ctx);
            if let Some(id) = args.version_id {
                opts = opts.with_custom_version_id(id);
            }
            if let Some(b) = binding {
                opts = opts.with_instance_binding(b);
            }
            Ok(LoaderInstallRequest::Fabric {
                mc_version,
                loader_version,
                options: opts,
            })
        }
        CliLoaderKind::Neoforge => {
            let java_exe = resolve_java_for_mc(args.java, args.layout, &mc_version)?;
            let mut opts = NeoForgeInstallOptions::for_storage(args.layout, java_exe, rule_ctx);
            if let Some(id) = args.version_id {
                opts = opts.with_custom_version_id(id);
            }
            if let Some(b) = binding {
                opts = opts.with_instance_binding(b);
            }
            Ok(LoaderInstallRequest::NeoForge {
                mc_version,
                loader_version,
                options: opts,
            })
        }
        CliLoaderKind::Forge => {
            let java_exe = resolve_java_for_mc(args.java, args.layout, &mc_version)?;
            let mut opts = ForgeInstallOptions::for_storage(args.layout, java_exe, rule_ctx);
            if let Some(id) = args.version_id {
                opts = opts.with_custom_version_id(id);
            }
            if let Some(br) = args.branch {
                opts = opts.with_branch(br);
            }
            if let Some(b) = binding {
                opts = opts.with_instance_binding(b);
            }
            Ok(LoaderInstallRequest::Forge {
                mc_version,
                loader_version,
                options: opts,
            })
        }
        CliLoaderKind::Optifine => {
            let (of_type, patch) = match args.optifine_type {
                Some(t) => (t, loader_version),
                None => LoaderService::parse_optifine_version(&loader_version)?,
            };
            let mode = if args.forge_mod {
                let inst_id =
                    args.instance
                        .ok_or_else(|| silex_core::CoreError::InvalidConfig {
                            detail: "--forge-mod requires --instance <id>".to_owned(),
                        })?;
                let inst = InstanceManager::new(args.layout.clone()).get(inst_id)?;
                OptiFineInstallMode::ForgeMod {
                    mods_dir: inst.mods_dir(),
                }
            } else {
                let java_exe = resolve_java_for_mc(args.java, args.layout, &mc_version)?;
                OptiFineInstallMode::Standalone {
                    java_executable: java_exe,
                }
            };
            let mut opts = OptiFineInstallOptions::for_storage(args.layout, mode);
            if let Some(id) = args.version_id {
                opts = opts.with_custom_version_id(id);
            }
            if !args.forge_mod
                && let Some(b) = binding
            {
                opts = opts.with_instance_binding(b);
            }
            Ok(LoaderInstallRequest::OptiFine {
                mc_version,
                optifine_type: of_type,
                patch,
                options: opts,
            })
        }
    }
}

fn resolve_java_for_mc(
    explicit: Option<PathBuf>,
    layout: &StorageLayout,
    mc_version: &str,
) -> silex_core::Result<PathBuf> {
    if let Some(path) = explicit {
        return Ok(path);
    }
    let required_major = load_required_java_major(layout, mc_version).unwrap_or(17);
    let installs = SystemJavaDetector.detect()?;
    let best = select_java_for_version(&installs, required_major)?;
    Ok(best.executable.clone())
}

fn load_required_java_major(layout: &StorageLayout, mc_version: &str) -> Option<u32> {
    let path: PathBuf = layout
        .shared_versions_dir()
        .join(mc_version)
        .join(format!("{mc_version}.json"));
    silex_core::minecraft::VersionMetadata::load_from_file(Path::new(&path))
        .ok()
        .map(|meta| meta.required_java_major_version())
}

fn load_or_default_config(paths: &LauncherPaths) -> silex_core::Result<AppConfig> {
    Ok(ConfigStore::from_paths(paths).load()?.config)
}
