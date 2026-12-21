//! `java` 子命令：探测本机 Java 运行时并验证 Minecraft 主版本匹配契约。

use clap::Subcommand;
use silex_core::java::{JavaDetector, SystemJavaDetector, select_java_for_version};

/// `java` 子命令支持的操作。
#[derive(Debug, Subcommand)]
pub(crate) enum JavaAction {
    /// 列出本机探测到的所有 Java 运行时，可选测试指定主版本的匹配结果。
    List {
        /// 目标 Minecraft 要求的 Java 主版本号（例如 `8`、`17`、`21`）。
        #[arg(long)]
        required: Option<u32>,
    },
}

/// 执行 `java` 调试操作。
pub(crate) fn run(action: JavaAction) -> silex_core::Result<()> {
    match action {
        JavaAction::List { required } => run_list(required),
    }
}

/// 探测本机所有 Java 运行时并输出详细信息，按需执行版本匹配校验。
fn run_list(required: Option<u32>) -> silex_core::Result<()> {
    let installations = SystemJavaDetector.detect()?;

    if installations.is_empty() {
        println!("未在本机探测到任何可用的 Java 运行时。");
    } else {
        println!("共探测到 {} 个 Java 运行时:", installations.len());
        for (idx, item) in installations.iter().enumerate() {
            let vendor = item.vendor.as_deref().unwrap_or("未知发行商");
            println!(
                "  [{}] Java {} ({}) | {} | {} | {}",
                idx + 1,
                item.major_version,
                item.raw_version,
                item.arch,
                vendor,
                item.executable.display()
            );
        }
    }

    if let Some(required_major) = required {
        match select_java_for_version(&installations, required_major) {
            Ok(selected) => {
                let vendor = selected.vendor.as_deref().unwrap_or("未知发行商");
                println!(
                    "\n匹配目标 Java {}: 选中 Java {} ({}) | {} | {} | {}",
                    required_major,
                    selected.major_version,
                    selected.raw_version,
                    selected.arch,
                    vendor,
                    selected.executable.display()
                );
            }
            Err(err) => {
                eprintln!("\n匹配目标 Java {} 失败: {}", required_major, err);
                return Err(err);
            }
        }
    }

    Ok(())
}
