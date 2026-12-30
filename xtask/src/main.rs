//! `xtask` 命令行入口。

#![forbid(unsafe_code)]
#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "xtask 为命令行门禁工具，需要向终端输出检查结果"
)]

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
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

    if cmd == "doc-sync" {
        return handle_doc_sync(&repo_root, &args[1..]);
    }

    if cmd == "check-commit-msg" {
        return handle_check_commit_msg(&args[1..]);
    }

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

fn handle_doc_sync(repo_root: &Path, extra_args: &[String]) -> ExitCode {
    let base_ref = if extra_args.first().map(String::as_str) == Some("--base") {
        extra_args.get(1).map(String::as_str)
    } else {
        None
    };

    match xtask::run_doc_sync(repo_root, base_ref) {
        Ok(hints) if hints.is_empty() => {
            println!("[xtask] doc-sync: 未检测到需要补充同步的域文档");
            ExitCode::SUCCESS
        }
        Ok(hints) => {
            println!(
                "[xtask] doc-sync 提示（非阻断）：检测到以下域变更，请确认是否需同提交更新对应文档："
            );
            for hint in hints {
                println!("  - {}（{}）", hint.doc_path, hint.reason);
                for file in hint.matched_files.iter().take(4) {
                    println!("      * {file}");
                }
                if hint.matched_files.len() > 4 {
                    println!("      * ... 共 {} 个文件", hint.matched_files.len());
                }
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("[xtask] doc-sync 跳过：{err}");
            ExitCode::SUCCESS
        }
    }
}

fn handle_check_commit_msg(extra_args: &[String]) -> ExitCode {
    let Some(msg_path) = extra_args.first() else {
        eprintln!("[xtask] 用法：cargo xtask check-commit-msg <commit-msg-file>");
        return ExitCode::FAILURE;
    };
    let content = match fs::read_to_string(msg_path) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("[xtask] 读取提交信息文件失败 {msg_path}：{err}");
            return ExitCode::FAILURE;
        }
    };
    let report = xtask::check_commit_message(&content);
    if report.is_ok() {
        ExitCode::SUCCESS
    } else {
        for item in &report.violations {
            eprintln!("[commit-msg] {item}");
        }
        ExitCode::FAILURE
    }
}

fn print_usage() {
    println!("用法：cargo xtask <子命令>");
    println!(
        "  arch-check                运行全量架构与卫生静态门禁（DAG + AST + 物理边界 + i18n + 配置同步）"
    );
    println!("  check-dag                 仅检查 Crate 依赖边界与模块单向 DAG");
    println!("  check-i18n                仅检查 7 语种国际化键与占位符一致性");
    println!("  doc-sync [--base <ref>]   按 docs/README.md 触发器提示待同步的工程文档（非阻断）");
    println!("  check-commit-msg <file>   校验提交信息符合 Conventional Commits 且不含 Emoji");
}
