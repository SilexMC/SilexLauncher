//! 实例资源与全局资源库图标离线读取辅助（优先已缓存 Modrinth 封面，缺失回退归档内嵌图）。

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Image, ImageFormat};
use silex_content::cache::{ImageCache, RemoteCache, transcode_icon_to_webp_128_with_backdrop};
use silex_content::modrinth::ProjectDetail;
use silex_content::store::{IndexedBlob, ResourceManager};

use crate::state::downloads::community::actions::cache::project_cache_key;
use crate::state::downloads::community::icons::CachedIcon;

/// 单次同步/检索最多提取的图标数量上限。
const MAX_ICONS_PER_LOAD: usize = 128;

fn detect_cached_image_format(bytes: &[u8]) -> ImageFormat {
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        ImageFormat::Gif
    } else {
        ImageFormat::Webp
    }
}

/// 尝试从本地持久化缓存中读取已关联 Modrinth 项目的封面图标（纯离线读盘，不触发网络请求）。
fn load_cached_modrinth_icon(
    blob: &IndexedBlob,
    remote_cache: Option<&RemoteCache>,
    image_cache: Option<&ImageCache>,
) -> Option<CachedIcon> {
    let project_id = blob
        .modrinth_project_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let (remote_cache, image_cache) = (remote_cache?, image_cache?);
    let key = project_cache_key(project_id);
    let entry = remote_cache
        .get_metadata(&key, Duration::MAX)
        .ok()?
        .into_value()?;
    let detail: ProjectDetail = serde_json::from_str(&entry.payload).ok()?;
    let icon_url = detail
        .icon_url
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty())?;
    let (cached, bytes) = image_cache
        .get_cached_image_with_bytes(icon_url)
        .ok()?
        .into_value()?;
    if bytes.is_empty() {
        return None;
    }
    let fmt = detect_cached_image_format(&bytes);
    Some(CachedIcon::new(
        Arc::new(Image::from_bytes(fmt, bytes)),
        cached.light_backdrop.unwrap_or(false),
    ))
}

/// 为指定的一组已纳管资源加载图标（最多 [`MAX_ICONS_PER_LOAD`] 张）。
pub(super) fn load_icons_for_blobs(
    mgr: &ResourceManager,
    blobs: &[&IndexedBlob],
    remote_cache: Option<&RemoteCache>,
    image_cache: Option<&ImageCache>,
) -> Vec<(String, CachedIcon)> {
    let mut icons = Vec::new();
    let mut seen = HashSet::new();
    for blob in blobs {
        if icons.len() >= MAX_ICONS_PER_LOAD {
            break;
        }
        let sha = blob.hashes.sha256.as_str();
        if !seen.insert(sha) {
            continue;
        }
        if let Some(modrinth_icon) = load_cached_modrinth_icon(blob, remote_cache, image_cache) {
            icons.push((sha.to_owned(), modrinth_icon));
            continue;
        }
        let Some(icon_entry) = blob.metadata.icon_path.as_deref() else {
            continue;
        };
        let Ok(Some(bytes)) = mgr.read_blob_icon_bytes(sha, icon_entry) else {
            continue;
        };
        let Ok((webp_bytes, _w, _h, light_backdrop)) =
            transcode_icon_to_webp_128_with_backdrop(&bytes)
        else {
            continue;
        };
        icons.push((
            sha.to_owned(),
            CachedIcon::new(
                Arc::new(Image::from_bytes(ImageFormat::Webp, webp_bytes)),
                light_backdrop,
            ),
        ));
    }
    icons
}
