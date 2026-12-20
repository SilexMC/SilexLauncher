//! `silex-cli`：SilexLauncher 内部调试与核心引擎联调工具。
//!
//! 仅依赖 `silex-core`，可在不编译 GPUI 的前提下快速验证配置、镜像路由、认证、下载与启动管线。

#![forbid(unsafe_code)]

use std::process::ExitCode;

use clap::{Parser, Subcommand};
use silex_core::auth::mc_authkit::offline;
use silex_core::config::{AppConfig, LauncherPaths};
use silex_core::mirror::{DefaultMirrorProvider, MirrorProvider, ResourceKind};
use silex_core::sanitizer::LogSanitizer;

/// SilexLauncher 官方默认公开 Azure App Client ID（OAuth 2.0 Public Client，非机密）。
const DEFAULT_MICROSOFT_CLIENT_ID: &str = "c7ed5fd1-6fc9-4702-a507-748d25bb1e8b";

/// SilexLauncher 核心引擎调试命令行工具。
#[derive(Debug, Parser)]
#[command(
    name = "silex-cli",
    version,
    about = "SilexLauncher 核心引擎内部调试工具"
)]
struct Cli {
    /// 子命令。
    #[command(subcommand)]
    command: Commands,
}

/// 支持的调试子命令。
#[derive(Debug, Subcommand)]
enum Commands {
    /// 输出当前环境路径、默认配置、镜像路由与 `mc-authkit` 连通性诊断。
    Info,
    /// 使用 `LogSanitizer` 对给定文本执行脱敏测试。
    Sanitize {
        /// 待脱敏的原始日志文本。
        text: String,
    },
}

/// 按“运行期环境变量 -> 编译期环境变量 -> 官方默认公开 ID”顺序解析微软 Client ID。
fn resolve_microsoft_client_id() -> String {
    if let Ok(runtime_id) = std::env::var("SILEX_MS_CLIENT_ID")
        && !runtime_id.trim().is_empty()
    {
        return runtime_id;
    }
    if let Some(compile_id) = option_env!("SILEX_MS_CLIENT_ID")
        && !compile_id.trim().is_empty()
    {
        return compile_id.to_owned();
    }
    DEFAULT_MICROSOFT_CLIENT_ID.to_owned()
}

#[tokio::main]
async fn main() -> ExitCode {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .try_init();

    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("silex-cli error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> silex_core::Result<()> {
    match cli.command {
        Commands::Info => {
            let paths = LauncherPaths::resolve()?;
            let config = AppConfig::with_default_minecraft_dir(paths.default_minecraft_dir());
            let mirror = DefaultMirrorProvider::new(config.mirror.clone());
            let candidates = mirror.resolve_candidates(
                ResourceKind::VersionMetadata,
                "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json",
            )?;
            let offline_smoke = offline::authenticate("Steve")?;

            println!("SilexLauncher Core CLI v{}", env!("CARGO_PKG_VERSION"));
            println!("配置目录: {}", paths.config_dir.display());
            println!("数据目录: {}", paths.data_dir.display());
            println!("默认游戏目录: {}", config.minecraft_dir.display());
            println!("版本隔离策略: {:?}", config.isolation);
            println!("微软公开 Client ID: {}", resolve_microsoft_client_id());
            println!("版本清单候选源: {}", candidates.join(" -> "));
            println!(
                "mc-authkit 离线自检: {} ({})",
                offline_smoke.username, offline_smoke.uuid
            );
        }
        Commands::Sanitize { text } => {
            let sanitizer = LogSanitizer::new();
            println!("{}", sanitizer.sanitize(&text));
        }
    }
    Ok(())
}
