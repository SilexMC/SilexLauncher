//! 实例内容与全局资源库纯辅助函数（格式探测、文件名净化、筛选统计）。

use gpui_kit::ImageFormat;
use silex_content::store::{IndexedBlob, InstanceResourceView, ResourceKind};

use crate::features::instances::resources::ResourceFilterKind;

/// 识别图标字节流的图片格式（优先魔数，缺失时回退至路径扩展名）。
#[allow(dead_code)]
pub(crate) fn detect_image_format(path: &str, bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some(ImageFormat::Png);
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(ImageFormat::Jpeg);
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(ImageFormat::Webp);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some(ImageFormat::Gif);
    }
    let lower = path.trim().to_ascii_lowercase();
    if lower.ends_with(".png") {
        Some(ImageFormat::Png)
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        Some(ImageFormat::Jpeg)
    } else if lower.ends_with(".webp") {
        Some(ImageFormat::Webp)
    } else if lower.ends_with(".gif") {
        Some(ImageFormat::Gif)
    } else {
        None
    }
}

/// 推断本地导入文件应挂载的资源类别。
pub(crate) fn infer_import_kind(
    detected: ResourceKind,
    file_name: &str,
    active_filter: ResourceFilterKind,
) -> ResourceKind {
    match detected {
        ResourceKind::Mod | ResourceKind::ResourcePack | ResourceKind::ShaderPack => {
            return detected;
        }
        ResourceKind::DataPack | ResourceKind::Unknown => {}
    }
    match active_filter {
        ResourceFilterKind::Mod => return ResourceKind::Mod,
        ResourceFilterKind::ResourcePack => return ResourceKind::ResourcePack,
        ResourceFilterKind::ShaderPack => return ResourceKind::ShaderPack,
        ResourceFilterKind::All => {}
    }
    let lower = file_name.trim().to_ascii_lowercase();
    if lower.ends_with(".jar") || lower.ends_with(".litemod") {
        ResourceKind::Mod
    } else {
        ResourceKind::ResourcePack
    }
}

/// 为全局资源库中的 blob 生成安全且可读的挂载文件名。
pub(crate) fn suggest_blob_filename(blob: &IndexedBlob) -> String {
    let base = blob
        .metadata
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| blob.metadata.name.trim());
    let raw = match blob
        .metadata
        .version
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(ver) if !base.is_empty() => format!("{base}-{ver}"),
        _ => base.to_owned(),
    };

    let mut sanitized = String::with_capacity(raw.len());
    let mut prev_dash = false;
    for ch in raw.chars() {
        let keep = ch.is_ascii_alphanumeric() || ch == '_' || ch == '.';
        if keep {
            sanitized.push(ch);
            prev_dash = false;
        } else if !prev_dash && !sanitized.is_empty() {
            sanitized.push('-');
            prev_dash = true;
        }
    }

    let trimmed = sanitized.trim_matches(|c| c == '.' || c == '-');
    let shortened: String = trimmed.chars().take(64).collect();
    let stem = shortened.trim_matches(|c| c == '.' || c == '-');
    let stem = if stem.is_empty() {
        let prefix_len = blob.hashes.sha256.len().min(12);
        &blob.hashes.sha256[..prefix_len]
    } else {
        stem
    };

    let ext = match blob.metadata.kind {
        ResourceKind::Mod => ".jar",
        _ => ".zip",
    };
    if stem.to_ascii_lowercase().ends_with(ext) {
        stem.to_owned()
    } else {
        format!("{stem}{ext}")
    }
}

/// 过滤可复用至实例根目录的全局资源库条目。
pub(crate) fn reusable_global_blobs<'a>(
    blobs: &'a [IndexedBlob],
    filter: ResourceFilterKind,
    query: &str,
) -> Vec<&'a IndexedBlob> {
    let kw = query.trim().to_ascii_lowercase();
    blobs
        .iter()
        .filter(|blob| {
            matches!(
                blob.metadata.kind,
                ResourceKind::Mod | ResourceKind::ResourcePack | ResourceKind::ShaderPack
            )
        })
        .filter(|blob| filter.matches(blob.metadata.kind))
        .filter(|blob| {
            if kw.is_empty() {
                return true;
            }
            blob.metadata.name.to_ascii_lowercase().contains(&kw)
                || blob
                    .metadata
                    .id
                    .as_deref()
                    .is_some_and(|id| id.to_ascii_lowercase().contains(&kw))
                || blob
                    .metadata
                    .authors
                    .iter()
                    .any(|a| a.to_ascii_lowercase().contains(&kw))
                || blob.hashes.sha256.to_ascii_lowercase().starts_with(&kw)
        })
        .collect()
}

/// 将作者列表压缩为适合单行副标题展示的摘要文本。
pub(crate) fn format_authors_summary(authors: &[String]) -> Option<String> {
    let valid: Vec<&str> = authors
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if valid.is_empty() {
        return None;
    }
    if valid.len() <= 2 {
        Some(valid.join(", "))
    } else {
        Some(format!("{}, {} +{}", valid[0], valid[1], valid.len() - 2))
    }
}

/// 从规范相对路径提取纯文件名。
pub(crate) fn resource_file_name(relative_path: &str) -> String {
    relative_path
        .rsplit('/')
        .next()
        .unwrap_or(relative_path)
        .to_owned()
}

/// 计算资源行展示名称（优先非空元数据名称，否则回退剥离 `.disabled` 的文件名）。
pub(crate) fn resource_display_name(view: &InstanceResourceView) -> String {
    view.blob
        .as_ref()
        .map(|b| b.metadata.name.trim().to_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| {
            let file_name = resource_file_name(&view.reference.relative_path);
            file_name
                .strip_suffix(".disabled")
                .unwrap_or(&file_name)
                .to_owned()
        })
}

/// 统计指定筛选分类下的资源条目数。
pub(crate) fn count_by_filter(items: &[InstanceResourceView], filter: ResourceFilterKind) -> usize {
    items
        .iter()
        .filter(|view| filter.matches(view.reference.kind))
        .count()
}
