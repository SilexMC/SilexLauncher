//! `xtask` 命令行入口。

#![forbid(unsafe_code)]
#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "xtask 为命令行门禁工具，需要向终端输出检查结果"
)]

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("arch-check");

    let repo_root = match resolve_repo_root() {
        Ok(root) => root,
        Err(err) => {
            eprintln!("[xtask] 无法定位仓库根目录：{err}");
            return ExitCode::FAILURE;
        }
    };

    let report = match cmd {
        "arch-check" | "check-all" => xtask::run_arch_check(&repo_root),
        "check-dag" => xtask::check_dag_only(&repo_root),
        "check-i18n" => xtask::check_i18n_only(&repo_root),
        "--help" | "-h" | "help" => {
            print_usage();
            return ExitCode::SUCCESS;
        }
        other => {
            eprintln!("[xtask] 未知子命令：{other}");
            print_usage();
            return ExitCode::FAILURE;
        }
    };

    if report.is_ok() {
        println!("[xtask] {cmd} passed");
        ExitCode::SUCCESS
    } else {
        eprintln!(
            "[xtask] {cmd} failed with {} violation(s):",
            report.violations.len()
        );
        for (idx, item) in report.violations.iter().enumerate() {
            eprintln!("  {}. {item}", idx + 1);
        }
        ExitCode::FAILURE
    }
}

fn resolve_repo_root() -> Result<PathBuf, String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir.parent().map(PathBuf::from).ok_or_else(|| {
        format!(
            "CARGO_MANIFEST_DIR 缺少上级目录：{}",
            manifest_dir.display()
        )
    })
}

fn print_usage() {
    println!("用法：cargo xtask <子命令>");
    println!("  arch-check   运行全量架构与卫生静态门禁（DAG + AST + 物理边界 + i18n）");
    println!("  check-dag    仅检查 Crate 依赖边界与模块单向 DAG");
    println!("  check-i18n   仅检查 7 语种国际化键与占位符一致性");
}
