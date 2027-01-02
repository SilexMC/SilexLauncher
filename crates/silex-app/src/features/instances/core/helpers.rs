//! 实例设置、图标校验、外部导入与 `.mrpack` 导出纯逻辑辅助函数。

use std::path::Path;

use silex_content::modpack::ExportFormat;
use silex_content::store::{ExternalLayoutKind, ExternalVersionCandidate, ImportExternalRequest};
use silex_core::instance::LoaderSpec;

use crate::features::instances::core::store::loader_badge_label;

/// 支持的自定义实例图标文件扩展名（小写）。
pub(crate) const SUPPORTED_ICON_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif"];

/// 校验用户选择的自定义图标扩展名并返回规范小写扩展名；失败返回 i18n 键。
pub fn validate_custom_icon_path(path: &Path) -> Result<&'static str, &'static str> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .ok_or("versions.icon_invalid_format")?;
    SUPPORTED_ICON_EXTENSIONS
        .iter()
        .copied()
        .find(|allowed| *allowed == ext)
        .ok_or("versions.icon_invalid_format")
}

/// 根据实例 ID、导出版本号与格式生成安全的整合包文件名预览。
pub fn build_export_filename(instance_id: &str, version_raw: &str, format: ExportFormat) -> String {
    let id = sanitize_filename_segment(instance_id, "instance");
    let ver = sanitize_filename_segment(version_raw, "1.0.0");
    format!("{id}-{ver}.{}", format.extension())
}

/// 校验实例改名输入；返回去首尾空白后的新名称或 i18n 错误键。
pub fn validate_rename_name(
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
pub fn validate_duplicate_name(raw_name: &str) -> Result<String, &'static str> {
    let trimmed = raw_name.trim();
    if trimmed.is_empty() {
        return Err("versions.duplicate_empty_error");
    }
    Ok(trimmed.to_owned())
}

/// 基于默认副本名称与现有实例名称列表，生成首个不重名的默认副本名称。
///
/// 若 `base_default`（去首尾空白后）尚不存在，直接返回该名称；
/// 否则按 `"{base_default} 2"`、`"{base_default} 3"` 依次递增直至唯一。
pub(in crate::features::instances) fn suggest_unique_duplicate_name(
    base_default: &str,
    existing_names: &[&str],
) -> String {
    let base = base_default.trim();
    if !existing_names.iter().any(|name| name.trim() == base) {
        return base.to_owned();
    }
    let mut suffix: usize = 2;
    loop {
        let candidate = format!("{base} {suffix}");
        if !existing_names.iter().any(|name| name.trim() == candidate) {
            return candidate;
        }
        suffix += 1;
    }
}

/// 从外部目录路径推断默认实例显示名称。
pub fn infer_dir_display_name(dir: &Path) -> String {
    dir.file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Imported Instance")
        .to_owned()
}

/// 格式化外部游戏目录探测到的版本与加载器单行摘要（例如 `MC 1.21.1 · Fabric 0.16.10` 或 `MC 1.21.4`）。
pub fn format_external_probe_summary(mc_version: &str, loader: &LoaderSpec) -> String {
    match loader_badge_label(loader) {
        Some(badge) => format!("MC {mc_version} · {badge}"),
        None => format!("MC {mc_version}"),
    }
}

/// 基于外部目录探测候选与用户可选自定义名称构造全量迁入请求（默认包含存档与图标）。
pub fn build_external_import_request(
    layout: ExternalLayoutKind,
    candidate: &ExternalVersionCandidate,
    custom_name: &str,
) -> ImportExternalRequest {
    let trimmed = custom_name.trim();
    let final_name = if trimmed.is_empty() {
        candidate.suggested_name.as_str()
    } else {
        trimmed
    };
    ImportExternalRequest::new(&candidate.game_dir, final_name, &candidate.mc_version)
        .with_loader(candidate.loader.clone())
        .with_saves(true)
        .with_icon_path(candidate.icon_path.clone())
        .with_detected_layout(layout)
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

#[cfg(test)]
#[path = "../../../../tests/unit/features/instances/helpers.rs"]
mod tests;
