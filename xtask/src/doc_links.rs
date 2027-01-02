//! 工程文档相对 Markdown 链接完整性静态检查。
//!
//! 扫描 `docs/`、`AGENTS.md` 与 `README.md` 中的相对 Markdown 链接，
//! 在代码重构或删改文档后即时拦截断链，防止文档悄然腐烂。

use std::fs;
use std::path::Path;

use crate::CheckReport;
use crate::fs_walk::{collect_files, rel_slash};

/// 校验活跃工程文档中的所有相对 Markdown 链接目标是否存在。
pub(crate) fn check_doc_links(repo_root: &Path) -> CheckReport {
    let mut report = CheckReport::default();

    let mut targets = Vec::new();
    for top_doc in ["AGENTS.md", "README.md"] {
        let path = repo_root.join(top_doc);
        if path.exists() {
            targets.push(path);
        }
    }

    let docs_dir = repo_root.join("docs");
    if docs_dir.exists() {
        match collect_files(&docs_dir) {
            Ok(files) => {
                for file in files {
                    if file.extension().is_some_and(|ext| ext == "md") {
                        targets.push(file);
                    }
                }
            }
            Err(err) => report.push(err),
        }
    }

    for doc_path in targets {
        check_single_markdown_file(repo_root, &doc_path, &mut report);
    }

    report
}

fn check_single_markdown_file(repo_root: &Path, doc_path: &Path, report: &mut CheckReport) {
    let rel = rel_slash(repo_root, doc_path);
    let content = match fs::read_to_string(doc_path) {
        Ok(c) => c,
        Err(err) => {
            report.push(format!("读取文档失败 {rel}：{err}"));
            return;
        }
    };

    let Some(base_dir) = doc_path.parent() else {
        return;
    };

    for (line_no, raw_target) in extract_markdown_links(&content) {
        let Some(rel_target) = normalize_relative_link(&raw_target) else {
            continue;
        };
        let resolved = base_dir.join(rel_target);
        if !resolved.exists() {
            report.push(format!(
                "文档存在断链 {rel}:{line_no} -> `{raw_target}`（目标路径不存在）"
            ));
        }
    }
}

/// 从 Markdown 文本中提取所有行内链接 `(行号, 目标)`（跳过围栏代码块与行内代码段）。
#[must_use]
pub fn extract_markdown_links(content: &str) -> Vec<(usize, String)> {
    let mut links = Vec::new();
    let mut in_fence = false;

    for (idx, line) in content.lines().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        extract_links_in_line(line, idx + 1, &mut links);
    }

    links
}

fn extract_links_in_line(line: &str, line_no: usize, out: &mut Vec<(usize, String)>) {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut in_inline_code = false;

    while i < bytes.len() {
        if bytes[i] == b'`' {
            in_inline_code = !in_inline_code;
            i += 1;
            continue;
        }
        if in_inline_code {
            i += 1;
            continue;
        }

        if bytes[i] == b'[' {
            let Some(close_bracket) = find_closing_bracket(bytes, i + 1) else {
                i += 1;
                continue;
            };
            if close_bracket + 1 < bytes.len()
                && bytes[close_bracket + 1] == b'('
                && let Some(close_paren) = find_closing_paren(bytes, close_bracket + 2)
            {
                let target = line[close_bracket + 2..close_paren].trim();
                if !target.is_empty() {
                    out.push((line_no, target.to_owned()));
                }
                i = close_paren + 1;
                continue;
            }
            i = close_bracket + 1;
            continue;
        }

        i += 1;
    }
}

fn find_closing_bracket(bytes: &[u8], mut i: usize) -> Option<usize> {
    let mut in_code = false;
    while i < bytes.len() {
        match bytes[i] {
            b'`' => in_code = !in_code,
            b'\\' if !in_code => i += 1,
            b']' if !in_code => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

fn find_closing_paren(bytes: &[u8], mut i: usize) -> Option<usize> {
    let mut depth = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'(' => depth += 1,
            b')' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn normalize_relative_link(raw: &str) -> Option<&str> {
    // 去掉可选标题部分（如 `path.md "title"`）
    let target = raw.split_whitespace().next()?;
    let target = target.trim_start_matches('<').trim_end_matches('>');

    // 跳过纯锚点、外部 URL 与协议链接
    if target.is_empty()
        || target.starts_with('#')
        || target.starts_with("http://")
        || target.starts_with("https://")
        || target.starts_with("mailto:")
        || target.starts_with("file://")
    {
        return None;
    }

    // 剥离 `#anchor` 片段
    let path_part = target.split('#').next().unwrap_or("");
    if path_part.is_empty() {
        return None;
    }

    Some(path_part)
}
