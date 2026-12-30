//! 跨平台文件系统遍历与相对路径工具。

use std::fs;
use std::path::{Path, PathBuf};

/// 递归收集目录下所有文件（按路径字典序稳定排序）。
pub(crate) fn collect_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    walk_recursive(root, &mut files)?;
    files.sort();
    Ok(files)
}

fn walk_recursive(dir: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    if !dir.exists() {
        return Ok(());
    }
    let entries = fs::read_dir(dir).map_err(|e| format!("读取目录失败 {}：{e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("遍历目录项失败 {}：{e}", dir.display()))?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|e| format!("获取文件类型失败 {}：{e}", path.display()))?;
        if file_type.is_dir() {
            walk_recursive(&path, files)?;
        } else if file_type.is_file() {
            files.push(path);
        }
    }
    Ok(())
}

/// 将路径转为相对仓库根目录的 `/` 分隔字符串。
pub(crate) fn rel_slash(repo_root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(repo_root).unwrap_or(path);
    rel.to_string_lossy().replace('\\', "/")
}

/// 将 `crates/<crate>/src/.../*.rs` 转为当前文件所在的模块路径段（不含 `crate` 前缀）。
///
/// 例如：
/// - `crates/silex-core/src/lib.rs` -> `[]`
/// - `crates/silex-core/src/net.rs` -> `["net"]`
/// - `crates/silex-core/src/net/client.rs` -> `["net", "client"]`
pub(crate) fn file_to_module_path(crate_src_dir: &Path, file_path: &Path) -> Vec<String> {
    let rel = file_path.strip_prefix(crate_src_dir).unwrap_or(file_path);
    let mut segments: Vec<String> = rel
        .components()
        .filter_map(|c| c.as_os_str().to_str().map(str::to_owned))
        .collect();
    if let Some(last) = segments.last_mut()
        && let Some(stem) = last.strip_suffix(".rs")
    {
        *last = stem.to_owned();
    }
    if matches!(
        segments.last().map(String::as_str),
        Some("lib" | "main" | "mod")
    ) {
        segments.pop();
    }
    segments
}
