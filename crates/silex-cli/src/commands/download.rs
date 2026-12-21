//! `silex-cli download` 子命令：原版版本列表查询与完整下载安装调试。

use std::path::PathBuf;
use std::sync::Arc;

use clap::Subcommand;
use silex_core::config::{AppConfig, ConfigStore, LauncherPaths};
use silex_core::minecraft::{InstallEvent, InstallOptions, VanillaInstaller, VersionType};
use silex_core::net::{
    DefaultMirrorProvider, DownloaderConfig, HttpClientOptions, MirrorProvider, build_http_client,
};
use tokio_util::sync::CancellationToken;

/// `download` 子命令操作集。
#[derive(Debug, Subcommand)]
pub(crate) enum DownloadAction {
    /// 拉取并列出可下载的 Minecraft 原版版本。
    List {
        /// 包含快照与远古版本（默认仅展示正式版）。
        #[arg(long)]
        all: bool,
        /// 最多展示的版本条数。
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// 下载并安装指定版本 ID 的完整原版文件。
    Install {
        /// 目标 Minecraft 版本 ID（例如 `1.21.4`、`1.8.9`）。
        version: String,
        /// 可选覆写目标 `.minecraft` 根目录。
        #[arg(long)]
        mc_dir: Option<PathBuf>,
    },
}

/// 执行 `download` 子命令。
pub(crate) async fn run(action: DownloadAction) -> silex_core::Result<()> {
    let paths = LauncherPaths::resolve()?;
    let config = load_or_default_config(&paths)?;
    let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
    let mirror: Arc<dyn MirrorProvider> =
        Arc::new(DefaultMirrorProvider::new(config.mirror.clone()));
    let downloader_cfg = DownloaderConfig {
        max_concurrency: config.max_concurrent_downloads.max(1),
        ..DownloaderConfig::default()
    };
    let installer = VanillaInstaller::new(client, mirror, downloader_cfg)?;
    let cache_path = paths.cache_dir.join("version_manifest_v2.json");

    match action {
        DownloadAction::List { all, limit } => {
            run_list(&installer, &config.minecraft_dir, cache_path, all, limit).await
        }
        DownloadAction::Install { version, mc_dir } => {
            let target_dir = mc_dir.unwrap_or(config.minecraft_dir);
            run_install(&installer, &version, target_dir, cache_path).await
        }
    }
}

/// 执行 `download list`：拉取并展示版本总清单。
async fn run_list(
    installer: &VanillaInstaller,
    minecraft_dir: &std::path::Path,
    cache_path: PathBuf,
    all: bool,
    limit: usize,
) -> silex_core::Result<()> {
    let options = InstallOptions::new(minecraft_dir).with_manifest_cache_path(cache_path);
    let manifest = installer.fetch_manifest(&options).await?;
    println!(
        "最新正式版: {} | 最新快照: {}",
        manifest.latest.release, manifest.latest.snapshot
    );

    let entries: Vec<_> = if all {
        manifest.versions.iter().collect()
    } else {
        manifest.filter_by_type(VersionType::Release)
    };

    println!("共匹配 {} 个版本，展示前 {} 条：", entries.len(), limit);
    for entry in entries.into_iter().take(limit) {
        println!(
            "  {:<16} {:<10} {}",
            entry.id,
            format_version_type(entry.version_type),
            entry.release_time
        );
    }
    Ok(())
}

/// 执行 `download install`：下载并安装指定原版版本。
async fn run_install(
    installer: &VanillaInstaller,
    version: &str,
    target_dir: PathBuf,
    cache_path: PathBuf,
) -> silex_core::Result<()> {
    let options = InstallOptions::new(&target_dir).with_manifest_cache_path(cache_path);
    let progress = Arc::new(|event: InstallEvent| match event {
        InstallEvent::FetchingManifest => println!("[1/4] 正在拉取版本总清单..."),
        InstallEvent::DownloadingVersionMetadata { version_id } => {
            println!("[2/4] 正在下载版本元数据 {version_id}.json...")
        }
        InstallEvent::DownloadingAssetIndex { index_id } => {
            println!("[3/4] 正在下载资源索引 {index_id}.json...")
        }
        InstallEvent::DownloadingFiles { total_files } => {
            println!("[4/4] 正在并发下载与校验 {total_files} 个文件...")
        }
        InstallEvent::DownloadProgress(_) => {}
        InstallEvent::Completed {
            total_files,
            downloaded_files,
            skipped_files,
        } => {
            println!(
                "安装完成：总计 {total_files} 个文件（新下载 {downloaded_files}，跳过 {skipped_files}）"
            );
        }
    });

    let report = installer
        .install_version(version, &options, CancellationToken::new(), Some(progress))
        .await?;
    println!("版本元数据路径: {}", report.version_json_path.display());
    if let Some(jar_path) = &report.client_jar_path {
        println!("客户端本体路径: {}", jar_path.display());
    }
    println!(
        "传输统计: 新下载 {} 字节，跳过校验命中 {} 字节",
        report.downloaded_bytes, report.skipped_bytes
    );
    Ok(())
}

/// 加载持久化配置，文件缺失时使用默认配置。
fn load_or_default_config(paths: &LauncherPaths) -> silex_core::Result<AppConfig> {
    let store = ConfigStore::from_paths(paths);
    let loaded = store.load()?;
    Ok(loaded.config)
}

/// 将 [`VersionType`] 格式化为简洁标签。
fn format_version_type(version_type: VersionType) -> &'static str {
    match version_type {
        VersionType::Release => "release",
        VersionType::Snapshot => "snapshot",
        VersionType::OldBeta => "old_beta",
        VersionType::OldAlpha => "old_alpha",
        VersionType::Unknown => "unknown",
    }
}
