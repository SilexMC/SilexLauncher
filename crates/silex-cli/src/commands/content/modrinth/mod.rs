//! `silex-cli modrinth` 调试子命令：Modrinth 搜索、详情、安装、更新与 `.mrpack` 导入导出。

mod pack;

use std::path::PathBuf;

use clap::{Subcommand, ValueEnum};
use silex_content::modrinth::{
    InstallTarget, ModrinthClient, ModrinthInstallOptions, ModrinthInstaller, ProjectType,
    SearchQuery, SearchSort,
};
use silex_content::store::{ResourceKind, ResourceManager};
use silex_core::net::{HttpClientOptions, build_http_client};
use silex_core::platform::config::{AppConfig, ConfigStore, LauncherPaths, StorageLayout};
use tokio_util::sync::CancellationToken;

pub(crate) use pack::{PackExportArgs, PackImportArgs};

/// CLI 可选的 Modrinth 项目类型。
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum CliProjectType {
    /// 模组。
    Mod,
    /// 整合包。
    Modpack,
    /// 资源包。
    Resourcepack,
    /// 光影包。
    Shader,
    /// 数据包。
    Datapack,
}

impl From<CliProjectType> for ProjectType {
    fn from(value: CliProjectType) -> Self {
        match value {
            CliProjectType::Mod => Self::Mod,
            CliProjectType::Modpack => Self::Modpack,
            CliProjectType::Resourcepack => Self::ResourcePack,
            CliProjectType::Shader => Self::Shader,
            CliProjectType::Datapack => Self::DataPack,
        }
    }
}

/// CLI 可选的排序方式。
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum CliSearchSort {
    /// 综合相关性。
    Relevance,
    /// 下载量。
    Downloads,
    /// 关注数。
    Follows,
    /// 最新创建。
    Newest,
    /// 最近更新。
    Updated,
}

impl From<CliSearchSort> for SearchSort {
    fn from(value: CliSearchSort) -> Self {
        match value {
            CliSearchSort::Relevance => Self::Relevance,
            CliSearchSort::Downloads => Self::Downloads,
            CliSearchSort::Follows => Self::Follows,
            CliSearchSort::Newest => Self::Newest,
            CliSearchSort::Updated => Self::Updated,
        }
    }
}

/// `modrinth` 子命令操作集。
#[derive(Debug, Subcommand)]
pub(crate) enum ModrinthAction {
    /// 搜索 Modrinth 5 类社区资源。
    Search {
        /// 可选关键词。
        query: Option<String>,
        /// 项目类型筛选。
        #[arg(long = "type", value_enum)]
        project_type: Option<CliProjectType>,
        /// Minecraft 版本筛选。
        #[arg(long = "mc")]
        mc_version: Option<String>,
        /// 加载器筛选（如 fabric / neoforge / forge）。
        #[arg(long)]
        loader: Option<String>,
        /// 排序方式。
        #[arg(long, value_enum, default_value_t = CliSearchSort::Relevance)]
        sort: CliSearchSort,
        /// 单页返回条数上限。
        #[arg(long, default_value_t = 10)]
        limit: u32,
    },
    /// 查看单个 Modrinth 项目详情与最近版本。
    Info {
        /// 项目 ID 或 slug。
        id_or_slug: String,
    },
    /// 安装 Modrinth 项目或指定版本到目标独立实例。
    Install {
        /// 项目 ID 或 slug（配合 `--version` 可直接安装指定版本 ID）。
        id_or_slug: String,
        /// 目标独立实例稳定 ID。
        #[arg(long)]
        instance: String,
        /// 可选指定 Modrinth 版本 ID。
        #[arg(long)]
        version: Option<String>,
        /// 可选目标 Minecraft 版本号。
        #[arg(long = "mc")]
        mc_version: Option<String>,
        /// 可选目标加载器。
        #[arg(long)]
        loader: Option<String>,
        /// 若安装数据包，指定目标存档目录名。
        #[arg(long)]
        world: Option<String>,
        /// 跳过自动解析 `required` 前置依赖。
        #[arg(long)]
        no_deps: bool,
        /// 可选覆写方案 A 存储根目录。
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// 检查指定实例已登记资源的可更新项，可选立即应用写时复制更新。
    Updates {
        /// 目标独立实例稳定 ID。
        instance: String,
        /// 目标 Minecraft 版本号。
        #[arg(long = "mc")]
        mc_version: String,
        /// 可选目标加载器。
        #[arg(long)]
        loader: Option<String>,
        /// 立即应用全部更新。
        #[arg(long)]
        apply: bool,
        /// 可选覆写方案 A 存储根目录。
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// 导入 `.mrpack` 整合包为方案 A 独立实例。
    ImportPack(PackImportArgs),
    /// 将方案 A 独立实例导出为标准 `.mrpack` 整合包。
    ExportPack(PackExportArgs),
}

/// 执行 `modrinth` 子命令。
pub(crate) async fn run(action: ModrinthAction) -> silex_content::Result<()> {
    let (config, http_client) = load_http_context()?;
    let client = ModrinthClient::new(http_client.clone());

    match action {
        ModrinthAction::Search {
            query,
            project_type,
            mc_version,
            loader,
            sort,
            limit,
        } => {
            run_search(
                &client,
                query,
                project_type,
                mc_version,
                loader,
                sort,
                limit,
            )
            .await
        }
        ModrinthAction::Info { id_or_slug } => run_info(&client, &id_or_slug).await,
        ModrinthAction::Install {
            id_or_slug,
            instance,
            version,
            mc_version,
            loader,
            world,
            no_deps,
            root,
        } => {
            let mgr = resolve_manager(&config, root)?;
            let installer = ModrinthInstaller::new(client.clone(), mgr);
            let opts = InstallCliArgs {
                id_or_slug: &id_or_slug,
                instance,
                version,
                mc_version,
                loader,
                world,
                no_deps,
            };
            run_install(&client, &installer, opts).await
        }
        ModrinthAction::Updates {
            instance,
            mc_version,
            loader,
            apply,
            root,
        } => {
            let mgr = resolve_manager(&config, root)?;
            let installer = ModrinthInstaller::new(client, mgr);
            run_updates(&installer, &instance, &mc_version, loader.as_deref(), apply).await
        }
        ModrinthAction::ImportPack(args) => pack::run_import(args, &config, &http_client).await,
        ModrinthAction::ExportPack(args) => pack::run_export(args, &config, &client).await,
    }
}

async fn run_search(
    client: &ModrinthClient,
    query: Option<String>,
    project_type: Option<CliProjectType>,
    mc_version: Option<String>,
    loader: Option<String>,
    sort: CliSearchSort,
    limit: u32,
) -> silex_content::Result<()> {
    let res = client
        .search(
            &SearchQuery {
                query,
                project_type: project_type.map(Into::into),
                game_versions: mc_version.into_iter().collect(),
                loaders: loader.into_iter().collect(),
                index: sort.into(),
                limit,
                ..SearchQuery::default()
            },
            CancellationToken::new(),
        )
        .await?;
    println!(
        "Modrinth 搜索命中 {} 条（展示 {} 条）：",
        res.total_hits,
        res.hits.len()
    );
    for hit in res.hits {
        println!(
            "  [{}] {} ({}) | 下载 {}",
            hit.project_type.map(|t| t.as_str()).unwrap_or("-"),
            hit.title,
            hit.slug,
            hit.downloads
        );
    }
    Ok(())
}

async fn run_info(client: &ModrinthClient, id_or_slug: &str) -> silex_content::Result<()> {
    let detail = client
        .get_project(id_or_slug, CancellationToken::new())
        .await?;
    println!(
        "{} ({}) | ID={} | 类型={:?}",
        detail.title, detail.slug, detail.id, detail.project_type
    );
    println!("简介: {}", detail.description);
    println!("支持加载器: {}", detail.loaders.join(", "));
    println!("下载量: {} | 关注: {}", detail.downloads, detail.followers);
    println!("版本数: {}", detail.versions.len());
    Ok(())
}

struct InstallCliArgs<'a> {
    id_or_slug: &'a str,
    instance: String,
    version: Option<String>,
    mc_version: Option<String>,
    loader: Option<String>,
    world: Option<String>,
    no_deps: bool,
}

async fn run_install(
    client: &ModrinthClient,
    installer: &ModrinthInstaller,
    args: InstallCliArgs<'_>,
) -> silex_content::Result<()> {
    let target_ver = match args.version {
        Some(vid) => client.get_version(&vid, CancellationToken::new()).await?,
        None => {
            let list = client
                .list_project_versions(
                    args.id_or_slug,
                    &silex_content::modrinth::ListVersionsQuery {
                        loaders: args.loader.clone().into_iter().collect(),
                        game_versions: args.mc_version.clone().into_iter().collect(),
                        featured: None,
                        include_changelog: Some(false),
                    },
                    CancellationToken::new(),
                )
                .await?;
            list.into_iter().next().ok_or_else(|| {
                silex_content::ContentError::DependencyResolution {
                    detail: format!("no compatible version found for '{}'", args.id_or_slug),
                }
            })?
        }
    };
    let target = if let Some(world_folder) = args.world {
        InstallTarget::WorldDataPack {
            instance_id: args.instance,
            world_folder,
        }
    } else {
        let detail = client
            .get_project(&target_ver.project_id, CancellationToken::new())
            .await?;
        let kind = detail
            .project_type
            .and_then(ProjectType::to_resource_kind)
            .unwrap_or(ResourceKind::Mod);
        InstallTarget::InstanceDir {
            instance_id: args.instance,
            kind,
        }
    };
    let report = installer
        .install_version(
            &target_ver,
            &target,
            &ModrinthInstallOptions {
                game_version: args.mc_version,
                loader: args.loader,
                resolve_required_dependencies: !args.no_deps,
                lookup_existing_hashes_online: true,
                root_file_name: None,
            },
            CancellationToken::new(),
        )
        .await?;
    println!(
        "安装完成: {} ({}) | 前置依赖 {} | 跳过已存在 {}",
        report.root.file_name,
        if report.root.deduplicated {
            "复用"
        } else {
            "新下载"
        },
        report.dependencies.len(),
        report.skipped_existing_projects.len()
    );
    Ok(())
}

async fn run_updates(
    installer: &ModrinthInstaller,
    instance: &str,
    mc_version: &str,
    loader: Option<&str>,
    apply: bool,
) -> silex_content::Result<()> {
    if apply {
        let report = installer
            .update_instance_resources(instance, None, mc_version, loader, CancellationToken::new())
            .await?;
        println!(
            "批量更新完成: 检查 {} | 更新 {} | 已最新 {}",
            report.checked,
            report.updated.len(),
            report.up_to_date
        );
    } else {
        let candidates = installer
            .check_instance_updates(instance, None, mc_version, loader, CancellationToken::new())
            .await?;
        println!("可更新资源: {} 项", candidates.len());
        for c in candidates {
            println!(
                "  {} -> {} ({})",
                c.reference.relative_path, c.latest_file.filename, c.latest_version.version_number
            );
        }
    }
    Ok(())
}

fn load_http_context() -> silex_content::Result<(AppConfig, reqwest::Client)> {
    let paths = LauncherPaths::resolve()?;
    let config = ConfigStore::from_paths(&paths).load()?.config;
    let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
    Ok((config, client))
}

pub(super) fn resolve_manager(
    config: &AppConfig,
    root: Option<PathBuf>,
) -> silex_content::Result<ResourceManager> {
    let layout = root
        .map(StorageLayout::new)
        .unwrap_or_else(|| config.storage_layout());
    ResourceManager::open(layout)
}
