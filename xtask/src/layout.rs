//! 代码卫生检查：防巨石文件安全阀、零 `mod.rs`、零内联测试、零 `#[allow]`、零 Emoji 与 `unsafe` 围栏。

use std::fs;
use std::path::Path;

use crate::CheckReport;
use crate::ast_check::inspect_rust_source;
use crate::fs_walk::{collect_files, file_to_module_path, rel_slash};
use crate::rules::{
    APP_MAX_DETACH_COUNT, APP_STD_FS_ALLOWLIST, EXPECT_FILE_ALLOWLIST, MAX_SRC_FILE_LINES,
    SYMLINK_FILE_ALLOWLIST, UNSAFE_FILE_ALLOWLIST, WORKSPACE_CRATES,
};

/// 运行代码卫生与物理边界门禁。
pub(crate) fn check_layout_and_hygiene(repo_root: &Path) -> CheckReport {
    let mut report = CheckReport::default();

    for crate_name in WORKSPACE_CRATES {
        let crate_dir = repo_root.join("crates").join(crate_name);
        let src_dir = crate_dir.join("src");
        let tests_dir = crate_dir.join("tests");

        check_no_mod_rs(repo_root, &src_dir, &mut report);
        check_no_mod_rs(repo_root, &tests_dir, &mut report);
        check_src_files(repo_root, crate_name, &src_dir, &mut report);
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

    // 校验 cliff.toml 与 release-plz.toml 的变更日志核心规则一致，防止双配置漂移
    check_changelog_config_sync(repo_root, &mut report);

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

fn check_src_files(repo_root: &Path, crate_name: &str, src_dir: &Path, report: &mut CheckReport) {
    let files = match collect_files(src_dir) {
        Ok(f) => f,
        Err(err) => {
            report.push(err);
            return;
        }
    };

    let mut app_detach_total = 0usize;
    let mut app_detach_files: Vec<(String, usize)> = Vec::new();

    for path in files {
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let rel = rel_slash(repo_root, &path);
        let file_name = path.file_name().and_then(|n| n.to_str());
        if let Some(name) = file_name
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

        let is_dir_entry =
            matches!(file_name, Some("lib.rs" | "main.rs")) || path.with_extension("").is_dir();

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
                if !ast.expect_attrs.is_empty() && !EXPECT_FILE_ALLOWLIST.contains(&rel.as_str()) {
                    report.push(format!(
                        "白名单外禁止出现 #[expect(...)]（须消除根因或经审阅后登记至 EXPECT_FILE_ALLOWLIST）：{rel} -> {:?}",
                        ast.expect_attrs
                    ));
                }
                if !is_dir_entry && ast.module_shape.is_thin_reexport_shell() {
                    report.push(format!(
                        "禁止薄重导出兼容壳（无自有定义项且非目录入口模块）：{rel}"
                    ));
                }
                if ast.has_unix_symlink && !SYMLINK_FILE_ALLOWLIST.contains(&rel.as_str()) {
                    report.push(format!(
                        "白名单外禁止直接调用 std::os::unix::fs::symlink（请改用 silex_core::sys::fs::create_validated_symlink）：{rel}"
                    ));
                }
                if !ast.async_blocking_io.is_empty() {
                    let calls: Vec<&str> =
                        ast.async_blocking_io.iter().map(String::as_str).collect();
                    report.push(format!(
                        "async 上下文禁止直接调用同步阻塞 I/O（请改用 tokio::fs 或包入 tokio::task::spawn_blocking）：{rel} -> {calls:?}"
                    ));
                }
                if ast.listener_entity_calls > 0 {
                    report.push(format!(
                        "禁止在 .listener(...) 闭包直接作用域内调用 cx.entity()（共 {} 处；请直接使用 listener 提供的 this: &mut Self 与 cx: &mut Context<Self>，避免 GPUI 实体重入 panic）：{rel}",
                        ast.listener_entity_calls
                    ));
                }
                if crate_name == "silex-app" {
                    if ast.has_std_fs && !APP_STD_FS_ALLOWLIST.contains(&rel.as_str()) {
                        report.push(format!(
                            "silex-app 白名单外禁止直接引用 std::fs（业务逻辑请下沉至 silex-core / silex-content）：{rel}"
                        ));
                    }
                    if ast.detach_call_count > 0 {
                        app_detach_total += ast.detach_call_count;
                        app_detach_files.push((rel, ast.detach_call_count));
                    }
                }
            }
            Err(err) => report.push(format!("AST 解析失败 {rel}：{err}")),
        }
    }

    if crate_name == "silex-app" && app_detach_total > APP_MAX_DETACH_COUNT {
        app_detach_files.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let summary: Vec<String> = app_detach_files
            .iter()
            .map(|(file, count)| format!("{file} ({count})"))
            .collect();
        report.push(format!(
            "silex-app 生产代码 .detach() 调用总数超标：{app_detach_total} 次（棘轮上限 {APP_MAX_DETACH_COUNT}，超出 {} 次）；涉及文件：{}",
            app_detach_total - APP_MAX_DETACH_COUNT,
            summary.join(", ")
        ));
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
    if let Some((line_no, ch)) = find_first_emoji(content) {
        report.push(format!(
            "检测到禁用 Emoji（U+{:04X}）：{rel}:{line_no}",
            ch as u32
        ));
    }
}

/// 在文本中查找首个禁用 Emoji，返回 `(1-based 行号, 字符)`。
pub(crate) fn find_first_emoji(content: &str) -> Option<(usize, char)> {
    for (idx, line) in content.lines().enumerate() {
        if let Some(ch) = line.chars().find(|&c| is_emoji(c)) {
            return Some((idx + 1, ch));
        }
    }
    None
}

/// 校验 `cliff.toml` 与 `release-plz.toml` 的变更日志解析核心字段一致，避免双份配置漂移。
fn check_changelog_config_sync(repo_root: &Path, report: &mut CheckReport) {
    let cliff_path = repo_root.join("cliff.toml");
    let release_plz_path = repo_root.join("release-plz.toml");
    if !cliff_path.exists() || !release_plz_path.exists() {
        return;
    }

    let cliff_raw = match fs::read_to_string(&cliff_path) {
        Ok(s) => s,
        Err(err) => {
            report.push(format!("读取 cliff.toml 失败：{err}"));
            return;
        }
    };
    let rp_raw = match fs::read_to_string(&release_plz_path) {
        Ok(s) => s,
        Err(err) => {
            report.push(format!("读取 release-plz.toml 失败：{err}"));
            return;
        }
    };

    let cliff: toml::Value = match toml::from_str(&cliff_raw) {
        Ok(v) => v,
        Err(err) => {
            report.push(format!("解析 cliff.toml 失败：{err}"));
            return;
        }
    };
    let rp: toml::Value = match toml::from_str(&rp_raw) {
        Ok(v) => v,
        Err(err) => {
            report.push(format!("解析 release-plz.toml 失败：{err}"));
            return;
        }
    };

    // 若 release-plz.toml 使用 changelog_config 指向外部文件则跳过字段比对
    if rp
        .get("workspace")
        .and_then(|w| w.get("changelog_config"))
        .is_some()
    {
        return;
    }

    let Some(rp_changelog) = rp.get("changelog") else {
        report.push("release-plz.toml 缺少 [changelog] 配置节".to_owned());
        return;
    };

    let pairs: &[(&str, Option<&toml::Value>, Option<&toml::Value>)] = &[
        (
            "commit_parsers",
            cliff.get("git").and_then(|g| g.get("commit_parsers")),
            rp_changelog.get("commit_parsers"),
        ),
        (
            "commit_preprocessors",
            cliff.get("git").and_then(|g| g.get("commit_preprocessors")),
            rp_changelog.get("commit_preprocessors"),
        ),
        (
            "postprocessors",
            cliff.get("changelog").and_then(|c| c.get("postprocessors")),
            rp_changelog.get("postprocessors"),
        ),
        (
            "tag_pattern",
            cliff.get("git").and_then(|g| g.get("tag_pattern")),
            rp_changelog.get("tag_pattern"),
        ),
        (
            "protect_breaking_commits",
            cliff
                .get("git")
                .and_then(|g| g.get("protect_breaking_commits")),
            rp_changelog.get("protect_breaking_commits"),
        ),
        (
            "sort_commits",
            cliff.get("git").and_then(|g| g.get("sort_commits")),
            rp_changelog.get("sort_commits"),
        ),
    ];

    for (field, cliff_val, rp_val) in pairs {
        if cliff_val != rp_val {
            report.push(format!(
                "cliff.toml 与 release-plz.toml 的变更日志字段 `{field}` 不一致，请同步更新以维持单一事实源"
            ));
        }
    }
}

/// 校验提交信息是否满足 Conventional Commits 规范且不含禁用 Emoji。
#[must_use]
pub fn check_commit_message(message: &str) -> CheckReport {
    let mut report = CheckReport::default();

    if let Some((line_no, ch)) = find_first_emoji(message) {
        report.push(format!(
            "提交信息禁止包含 Emoji（U+{:04X}，位于第 {line_no} 行）",
            ch as u32
        ));
    }

    let first_line = message.lines().next().unwrap_or("").trim_end_matches('\r');
    if is_auto_git_subject(first_line) {
        return report;
    }

    if !is_conventional_subject(first_line) {
        report.push(format!(
            "提交标题不符合 Conventional Commits 规范（<type>(<scope>): <description>）：{first_line}"
        ));
    }

    report
}

fn is_auto_git_subject(line: &str) -> bool {
    const AUTO_PREFIXES: &[&str] = &["Merge ", "Revert \"", "fixup! ", "squash! ", "amend! "];
    AUTO_PREFIXES.iter().any(|p| line.starts_with(p))
}

fn is_conventional_subject(line: &str) -> bool {
    const ALLOWED_TYPES: &[&str] = &[
        "feat", "fix", "perf", "refactor", "style", "docs", "test", "build", "ci", "chore",
        "revert",
    ];
    let Some((prefix, desc)) = line.split_once(": ") else {
        return false;
    };
    if desc.trim().is_empty() {
        return false;
    }
    let prefix = prefix.strip_suffix('!').unwrap_or(prefix);
    if let Some((commit_type, rest)) = prefix.split_once('(') {
        let Some(scope) = rest.strip_suffix(')') else {
            return false;
        };
        let scope_ok = !scope.is_empty()
            && scope.bytes().all(|b| {
                b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b'.' | b'_' | b'/' | b'-')
            });
        ALLOWED_TYPES.contains(&commit_type) && scope_ok
    } else {
        ALLOWED_TYPES.contains(&prefix)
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
