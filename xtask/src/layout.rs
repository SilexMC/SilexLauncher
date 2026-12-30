//! 代码卫生检查：防巨石文件安全阀、零 `mod.rs`、零内联测试、零 `#[allow]`、零 Emoji 与 `unsafe` 围栏。

use std::fs;
use std::path::Path;

use crate::CheckReport;
use crate::ast_check::inspect_rust_source;
use crate::fs_walk::{collect_files, file_to_module_path, rel_slash};
use crate::rules::{MAX_SRC_FILE_LINES, UNSAFE_FILE_ALLOWLIST, WORKSPACE_CRATES};

/// 运行代码卫生与物理边界门禁。
pub(crate) fn check_layout_and_hygiene(repo_root: &Path) -> CheckReport {
    let mut report = CheckReport::default();

    for crate_name in WORKSPACE_CRATES {
        let crate_dir = repo_root.join("crates").join(crate_name);
        let src_dir = crate_dir.join("src");
        let tests_dir = crate_dir.join("tests");

        check_no_mod_rs(repo_root, &src_dir, &mut report);
        check_no_mod_rs(repo_root, &tests_dir, &mut report);
        check_src_files(repo_root, &src_dir, &mut report);
        check_dir_no_emoji(repo_root, &tests_dir, &mut report);
    }

    // 检查活跃文档与契约文件零 Emoji
    check_dir_no_emoji(repo_root, &repo_root.join("docs"), &mut report);
    for doc_file in ["AGENTS.md", "README.md"] {
        let path = repo_root.join(doc_file);
        if path.exists() {
            check_file_no_emoji(repo_root, &path, &mut report);
        }
    }

    report
}

fn check_no_mod_rs(repo_root: &Path, base_dir: &Path, report: &mut CheckReport) {
    let files = match collect_files(base_dir) {
        Ok(f) => f,
        Err(err) => {
            report.push(err);
            return;
        }
    };
    for path in files {
        if path.file_name().is_some_and(|n| n == "mod.rs") {
            report.push(format!(
                "禁止使用 mod.rs（须采用 Rust 2024 foo.rs + foo/ 风格）：{}",
                rel_slash(repo_root, &path)
            ));
        }
    }
}

fn check_src_files(repo_root: &Path, src_dir: &Path, report: &mut CheckReport) {
    let files = match collect_files(src_dir) {
        Ok(f) => f,
        Err(err) => {
            report.push(err);
            return;
        }
    };

    for path in files {
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let rel = rel_slash(repo_root, &path);
        if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && (name == "tests.rs" || name.ends_with("_tests.rs"))
        {
            report.push(format!("禁止在 src/ 放置测试文件：{rel}"));
        }

        let content = match fs::read_to_string(&path) {
            Ok(c) => c,
            Err(err) => {
                report.push(format!("读取文件失败 {rel}：{err}"));
                continue;
            }
        };

        let line_count = content.lines().count();
        if line_count > MAX_SRC_FILE_LINES {
            report.push(format!(
                "生产文件行数超限：{rel}（{line_count} 行，上限 {MAX_SRC_FILE_LINES}）"
            ));
        }

        check_text_no_emoji(&rel, &content, report);

        let mod_path = file_to_module_path(src_dir, &path);
        match inspect_rust_source(&content, &mod_path) {
            Ok(ast) => {
                for inline_mod in ast.inline_test_mods {
                    report.push(format!(
                        "禁止在 src/ 编写内联 #[cfg(test)] mod {inline_mod} {{ ... }}：{rel}"
                    ));
                }
                if ast.has_unsafe && !UNSAFE_FILE_ALLOWLIST.contains(&rel.as_str()) {
                    report.push(format!(
                        "白名单外禁止出现 unsafe 代码：{rel}（仅允许 {:?}）",
                        UNSAFE_FILE_ALLOWLIST
                    ));
                }
                if !ast.allow_attrs.is_empty() {
                    report.push(format!(
                        "生产代码禁止 #[allow(...)]（确需豁免请使用 #[expect(..., reason = \"...\")]）：{rel} -> {:?}",
                        ast.allow_attrs
                    ));
                }
            }
            Err(err) => report.push(format!("AST 解析失败 {rel}：{err}")),
        }
    }
}

fn check_dir_no_emoji(repo_root: &Path, dir: &Path, report: &mut CheckReport) {
    let files = match collect_files(dir) {
        Ok(f) => f,
        Err(err) => {
            report.push(err);
            return;
        }
    };
    for path in files {
        let is_text = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| matches!(ext, "rs" | "md" | "toml" | "yml" | "yaml"));
        if is_text {
            check_file_no_emoji(repo_root, &path, report);
        }
    }
}

fn check_file_no_emoji(repo_root: &Path, path: &Path, report: &mut CheckReport) {
    let rel = rel_slash(repo_root, path);
    match fs::read_to_string(path) {
        Ok(content) => check_text_no_emoji(&rel, &content, report),
        Err(err) => report.push(format!("读取文件失败 {rel}：{err}")),
    }
}

fn check_text_no_emoji(rel: &str, content: &str, report: &mut CheckReport) {
    for (idx, line) in content.lines().enumerate() {
        if let Some(ch) = line.chars().find(|&c| is_emoji(c)) {
            report.push(format!(
                "检测到禁用 Emoji（U+{:04X}）：{rel}:{}",
                ch as u32,
                idx + 1
            ));
            break;
        }
    }
}

/// 判断字符是否属于常见 Emoji Unicode 区间（不含中文标点与常见排版符号）。
fn is_emoji(c: char) -> bool {
    let code = c as u32;
    matches!(
        code,
        0x1F300..=0x1F5FF   // 杂项符号和象形文字
        | 0x1F600..=0x1F64F // 表情符号
        | 0x1F680..=0x1F6FF // 交通与地图符号
        | 0x1F700..=0x1F77F // 炼金术符号
        | 0x1F900..=0x1F9FF // 补充符号和象形文字
        | 0x1FA70..=0x1FAFF // 扩展符号和象形文字
        | 0x2600..=0x26FF   // 杂项符号（太阳/警告等 Emoji）
        | 0x2700..=0x27BF   // 装饰符号（对勾/叉号等）
    )
}
