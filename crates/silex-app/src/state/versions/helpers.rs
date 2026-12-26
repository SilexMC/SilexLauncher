//! 实例设置、图标校验、外部导入与 `.mrpack` 导出纯逻辑辅助函数。

use std::path::{Path, PathBuf};

use silex_content::store::ImportExternalRequest;
use silex_core::config::validate_safe_id;
use silex_core::instance::{LoaderKind, LoaderSpec};

/// 支持的自定义实例图标文件扩展名（小写）。
pub(crate) const SUPPORTED_ICON_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif"];

/// 校验用户选择的自定义图标扩展名并返回规范小写扩展名；失败返回 i18n 键。
pub(crate) fn validate_custom_icon_path(path: &Path) -> Result<&'static str, &'static str> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .ok_or("versions.icon_invalid_format")?;
    SUPPORTED_ICON_EXTENSIONS
        .iter()
        .copied()
        .find(|allowed| *allowed == ext)
        .ok_or("versions.icon_invalid_format")
}

/// 解析实例清单中的图标路径（相对路径相对于实例目录，不执行磁盘 stat）。
pub(crate) fn resolve_instance_icon_path(
    instance_dir: &Path,
    icon_path: Option<&Path>,
) -> Option<PathBuf> {
    let raw = icon_path?;
    if raw.as_os_str().is_empty() {
        return None;
    }
    if raw.is_absolute() {
        Some(raw.to_path_buf())
    } else {
        Some(instance_dir.join(raw))
    }
}

/// 根据实例 ID 与导出版本号生成安全的 `.mrpack` 文件名预览。
pub(crate) fn build_export_filename(instance_id: &str, version_raw: &str) -> String {
    let id = sanitize_filename_segment(instance_id, "instance");
    let ver = sanitize_filename_segment(version_raw, "1.0.0");
    format!("{id}-{ver}.mrpack")
}

/// 校验实例改名输入；返回去首尾空白后的新名称或 i18n 错误键。
pub(crate) fn validate_rename_name(
    current_name: &str,
    raw_new_name: &str,
) -> Result<String, &'static str> {
    let trimmed = raw_new_name.trim();
    if trimmed.is_empty() {
        return Err("versions.rename_empty_error");
    }
    if trimmed == current_name.trim() {
        return Err("versions.rename_unchanged_hint");
    }
    Ok(trimmed.to_owned())
}

/// 校验硬链接复制实例的目标显示名称；返回去首尾空白后的名称或 i18n 错误键。
pub(crate) fn validate_duplicate_name(raw_name: &str) -> Result<String, &'static str> {
    let trimmed = raw_name.trim();
    if trimmed.is_empty() {
        return Err("versions.duplicate_empty_error");
    }
    Ok(trimmed.to_owned())
}

/// 从外部目录路径推断默认实例显示名称。
pub(crate) fn infer_dir_display_name(dir: &Path) -> String {
    dir.file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Imported Instance")
        .to_owned()
}

/// 校验外部 `.minecraft` / PCL / HMCL 目录导入表单并构造 [`ImportExternalRequest`]。
pub(crate) fn validate_external_import_form(
    source_dir: Option<&Path>,
    raw_name: &str,
    raw_mc_version: &str,
    loader_kind: LoaderKind,
    raw_loader_version: &str,
    include_saves: bool,
) -> Result<ImportExternalRequest, &'static str> {
    let dir = source_dir
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or("versions.import_dir_required")?;

    let name = raw_name.trim();
    if name.is_empty() {
        return Err("versions.import_name_required");
    }

    let mc_version = raw_mc_version.trim();
    if mc_version.is_empty() || validate_safe_id("mc_version", mc_version).is_err() {
        return Err("versions.import_mc_required");
    }

    let loader = if loader_kind == LoaderKind::Vanilla {
        LoaderSpec::vanilla()
    } else {
        let loader_ver = raw_loader_version.trim();
        if loader_ver.is_empty() {
            return Err("versions.import_loader_ver_required");
        }
        LoaderSpec::new(loader_kind, loader_ver)
    };

    Ok(ImportExternalRequest::new(dir, name, mc_version)
        .with_loader(loader)
        .with_saves(include_saves))
}

fn sanitize_filename_segment(raw: &str, fallback: &str) -> String {
    let mapped: String = raw
        .trim()
        .chars()
        .map(|ch| {
            if ch.is_whitespace()
                || ch.is_control()
                || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            {
                '-'
            } else {
                ch
            }
        })
        .collect();
    let trimmed = mapped.trim_matches(|ch| ch == '.' || ch == '-');
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed.to_owned()
    }
}
