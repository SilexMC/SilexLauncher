//! `silex-cli` 子命令定义与分发入口。

mod auth;
mod content;
mod download;
mod info;
mod instance;
mod java;
mod launch;
mod loader;
mod sanitize;

use clap::Subcommand;

use auth::AuthAction;
use content::{ModrinthAction, ResourceAction};
use download::DownloadAction;
use instance::InstanceAction;
use java::JavaAction;
use launch::LaunchArgs;
use loader::LoaderAction;

/// 支持的调试子命令。
#[derive(Debug, Subcommand)]
pub(crate) enum Commands {
    /// 输出当前环境路径、默认配置、镜像路由与 `mc-authkit` 连通性诊断。
    Info,
    /// 使用 `LogSanitizer` 对给定文本执行脱敏测试。
    Sanitize {
        /// 待脱敏的原始日志文本。
        text: String,
    },
    /// 账号管理与认证流程调试（离线 / 微软正版）。
    Auth {
        /// 具体账号操作。
        #[command(subcommand)]
        action: AuthAction,
    },
    /// Minecraft 原版版本清单查询与下载安装调试。
    Download {
        /// 具体下载操作。
        #[command(subcommand)]
        action: DownloadAction,
    },
    /// 本机 Java 运行时自动探测与版本匹配调试。
    Java {
        /// 具体 Java 操作。
        #[command(subcommand)]
        action: JavaAction,
    },
    /// 组装启动命令、准备原生库并托管启动指定 Minecraft 版本。
    Launch(LaunchArgs),
    /// 方案 A 独立实例管理调试（列表、创建、改名、删除）。
    Instance {
        /// 具体实例操作。
        #[command(subcommand)]
        action: InstanceAction,
    },
    /// 全局内容寻址资源库、自动纳管、实例秒复制、外部导入与 GC 调试。
    Resource {
        /// 具体资源库操作。
        #[command(subcommand)]
        action: ResourceAction,
    },
    /// Modrinth 社区资源检索、安装、更新与 `.mrpack` 整合包导入导出调试。
    Modrinth {
        /// 具体 Modrinth 操作。
        #[command(subcommand)]
        action: ModrinthAction,
    },
    /// Mod Loader（Fabric / NeoForge / Forge / OptiFine）列表查询与安装调试。
    Loader {
        /// 具体 Loader 操作。
        #[command(subcommand)]
        action: LoaderAction,
    },
}

/// 根据解析到的子命令分发执行对应的调试操作。
pub(crate) async fn dispatch(command: Commands) -> silex_content::Result<()> {
    match command {
        Commands::Info => info::run()?,
        Commands::Sanitize { text } => sanitize::run(&text)?,
        Commands::Auth { action } => auth::run(action).await?,
        Commands::Download { action } => download::run(action).await?,
        Commands::Java { action } => java::run(action)?,
        Commands::Launch(args) => launch::run(args).await?,
        Commands::Instance { action } => instance::run(action)?,
        Commands::Resource { action } => content::run_resource(action)?,
        Commands::Modrinth { action } => content::run_modrinth(action).await?,
        Commands::Loader { action } => loader::run(action).await?,
    }
    Ok(())
}
