//! `silex-cli modrinth import-pack / export-pack` 整合包调试子命令实现。

use std::path::PathBuf;
use std::sync::Arc;

use clap::Args;
use silex_content::modpack::{
    ExportIncludeOptions, MrpackExportOptions, MrpackImportOptions, export_mrpack, import_mrpack,
};
use silex_content::modrinth::ModrinthClient;
use silex_core::net::{DefaultMirrorProvider, MirrorProvider};
use silex_core::platform::config::AppConfig;
use tokio_util::sync::CancellationToken;

use crate::commands::content::modrinth::resolve_manager;

/// `.mrpack` 导入参数。
#[derive(Debug, Args)]
pub(crate) struct PackImportArgs {
    /// `.mrpack` 文件路径。
    pub(crate) mrpack_path: PathBuf,
    /// 可选自定义实例显示名。
    #[arg(long)]
    pub(crate) name: Option<String>,
    /// 可选自定义实例稳定 ID。
    #[arg(long)]
    pub(crate) id: Option<String>,
    /// 跳过原版游戏与 Mod Loader 安装，仅导入资源与覆盖文件。
    #[arg(long)]
    pub(crate) skip_game: bool,
    /// 指定执行 NeoForge / Forge 安装器的 Java 路径。
    #[arg(long)]
    pub(crate) java: Option<PathBuf>,
    /// 可选覆写方案 A 存储根目录。
    #[arg(long)]
    pub(crate) root: Option<PathBuf>,
}

/// `.mrpack` 导出参数。
#[derive(Debug, Args)]
pub(crate) struct PackExportArgs {
    /// 目标独立实例稳定 ID。
    pub(crate) instance_id: String,
    /// 输出 `.mrpack` 文件路径。
    pub(crate) output_path: PathBuf,
    /// 整合包显示名称。
    #[arg(long)]
    pub(crate) name: Option<String>,
    /// 整合包版本号。
    #[arg(long, default_value = "1.0.0")]
    pub(crate) version: String,
    /// 一并导出 `saves/` 存档目录。
    #[arg(long)]
    pub(crate) include_saves: bool,
    /// 一并导出 `.disabled` 禁用资源。
    #[arg(long)]
    pub(crate) include_disabled: bool,
    /// 跳过在线 Modrinth SHA-512 反查瘦身（全部打入 `overrides/`）。
    #[arg(long)]
    pub(crate) offline: bool,
    /// 可选覆写方案 A 存储根目录。
    #[arg(long)]
    pub(crate) root: Option<PathBuf>,
}

/// 执行 `.mrpack` 导入。
pub(super) async fn run_import(
    args: PackImportArgs,
    config: &AppConfig,
    http_client: &reqwest::Client,
) -> silex_content::Result<()> {
    let mgr = resolve_manager(config, args.root)?;
    let mirror: Arc<dyn MirrorProvider> =
        Arc::new(DefaultMirrorProvider::new(config.mirror.clone()));
    let opts = MrpackImportOptions {
        instance_name: args.name,
        custom_id: args.id,
        install_game_and_loader: !args.skip_game,
        java_executable: args.java,
        mirror: Some(mirror),
        ..MrpackImportOptions::default()
    };

    let report = import_mrpack(
        &args.mrpack_path,
        &mgr,
        http_client,
        &opts,
        CancellationToken::new(),
    )
    .await?;
    println!(
        "导入完成: [{}] {} (MC {} / {:?})",
        report.instance.manifest.id, report.pack_name, report.mc_version, report.loader.kind
    );
    println!(
        "下载 {} | 复用 {} | 跳过纯服务端 {} | overrides {}",
        report.downloaded_files,
        report.deduplicated_files,
        report.skipped_server_only_files,
        report.extracted_override_files
    );
    Ok(())
}

/// 执行 `.mrpack` 导出。
pub(super) async fn run_export(
    args: PackExportArgs,
    config: &AppConfig,
    client: &ModrinthClient,
) -> silex_content::Result<()> {
    let mgr = resolve_manager(config, args.root)?;
    let opts = MrpackExportOptions {
        pack_name: args.name,
        pack_version: args.version,
        summary: None,
        include: ExportIncludeOptions {
            saves: args.include_saves,
            include_disabled: args.include_disabled,
            ..ExportIncludeOptions::default()
        },
        resolve_modrinth_online: !args.offline,
    };

    let report = export_mrpack(
        &args.instance_id,
        &args.output_path,
        &mgr,
        (!args.offline).then_some(client),
        &opts,
        CancellationToken::new(),
    )
    .await?;
    println!(
        "导出完成: {} ({} 字节) | 远程条目 {} | overrides {} ({} 字节)",
        report.output_path.display(),
        report.archive_size_bytes,
        report.remote_file_count,
        report.override_file_count,
        report.total_override_bytes
    );
    Ok(())
}
