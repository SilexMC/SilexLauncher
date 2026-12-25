//! `silex-cli`：SilexLauncher 内部调试与核心引擎联调工具。
//!
//! 仅依赖 `silex-core` 与 `silex-content`，可在不编译 GPUI 的前提下快速验证配置、镜像路由、认证、下载、启动与全局资源库管线。

#![forbid(unsafe_code)]

mod commands;

use std::process::ExitCode;

use clap::Parser;

use commands::Commands;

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

#[tokio::main]
async fn main() -> ExitCode {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .try_init();

    let cli = Cli::parse();
    match commands::dispatch(cli.command).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("silex-cli error: {err}");
            ExitCode::FAILURE
        }
    }
}
