//! `silex-cli` 子命令定义与分发入口。

mod info;
mod sanitize;

use clap::Subcommand;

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
}

/// 根据解析到的子命令分发执行对应的调试操作。
pub(crate) fn dispatch(command: Commands) -> silex_core::Result<()> {
    match command {
        Commands::Info => info::run(),
        Commands::Sanitize { text } => sanitize::run(&text),
    }
}
