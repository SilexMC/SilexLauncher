//! 实例资源自动纳管、启停/移除、本地导入与全局复用异步动作。

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{App, AsyncApp, Image, ImageFormat};
use rust_i18n::t;
use silex_content::cache::{ImageCache, RemoteCache, transcode_icon_to_webp_128_with_backdrop};
use silex_content::modrinth::ProjectDetail;
use silex_content::store::{BlobSearchQuery, IndexedBlob, ResourceKind, ResourceManager};

use crate::runtime::TokioRuntime;
use crate::state::downloads::community::actions::cache::project_cache_key;
use crate::state::downloads::community::icons::CachedIcon;
use crate::state::instances::resources::ResourceFilterKind;
use crate::state::instances::resources::helpers::infer_import_kind;
use crate::state::{AppState, ToastKind};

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

fn load_icons_for_blobs(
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

/// 异步执行实例资源目录自动纳管并加载合并展示视图与图标（优先已缓存 Modrinth 项目图标，缺失回退归档内嵌图）。
pub(crate) fn sync_and_load_instance(cx: &mut App, instance_id: String) {
    let (layout, resources, remote_cache, image_cache) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            app.resources.clone(),
            app.remote_cache(),
            app.image_cache(),
        )
    };
    let expected_instance_id = instance_id.clone();
    resources.update(cx, |s, cx| {
        if s.active_instance_id.as_deref() != Some(instance_id.as_str()) {
            s.updates.clear();
            s.updating_single_path = None;
            s.clear_icon_cache(cx);
            s.active_instance_id = Some(instance_id.clone());
        }
        s.syncing = true;
        s.last_error = None;
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            let report = mgr.sync_instance(&instance_id)?;
            let items = mgr.list_instance_resources(&instance_id, None)?;
            let blobs: Vec<&IndexedBlob> = items.iter().filter_map(|v| v.blob.as_ref()).collect();
            let icons = load_icons_for_blobs(
                &mgr,
                &blobs,
                remote_cache.as_deref(),
                image_cache.as_deref(),
            );
            Ok((report, items, icons))
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            resources.update(cx, |s, cx| {
                if s.active_instance_id.as_deref() != Some(expected_instance_id.as_str()) {
                    return;
                }
                s.syncing = false;
                match outcome {
                    Ok(Ok(Ok((report, items, icons)))) => {
                        s.last_sync_report = Some(report);
                        s.items = items;
                        for (sha, icon) in icons {
                            s.icon_cache.insert_with_cx(sha, icon, cx);
                        }
                    }
                    Ok(Ok(Err(err))) => s.last_error = Some(err.to_string()),
                    Ok(Err(err)) => s.last_error = Some(err.to_string()),
                    Err(err) => s.last_error = Some(err.to_string()),
                }
                cx.notify();
            });
        });
    })
    .detach();
}

/// 切换实例内指定资源的启用/禁用状态并同步索引。
pub(crate) fn toggle_resource_enabled(
    cx: &mut App,
    instance_id: String,
    relative_path: String,
    enabled: bool,
) {
    let layout = cx.global::<AppState>().config.storage_layout();
    let id_for_refresh = instance_id.clone();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            mgr.set_resource_enabled(&instance_id, &relative_path, enabled)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(_))) => sync_and_load_instance(cx, id_for_refresh),
            Ok(Ok(Err(err))) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            _ => {}
        });
    })
    .detach();
}

/// 移除实例内指定资源（解除硬链接并清理索引引用与关联更新候选）。
pub(crate) fn remove_resource(cx: &mut App, instance_id: String, relative_path: String) {
    let (layout, resources) = {
        let app = cx.global::<AppState>();
        (app.config.storage_layout(), app.resources.clone())
    };
    let id_for_refresh = instance_id.clone();
    let rel_for_updates = relative_path.clone();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            mgr.remove_resource(&instance_id, &relative_path)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(_))) => {
                resources.update(cx, |s, cx| {
                    s.updates
                        .retain(|cand| cand.reference.relative_path != rel_for_updates);
                    cx.notify();
                });
                sync_and_load_instance(cx, id_for_refresh);
                AppState::push_toast(
                    cx,
                    ToastKind::Info,
                    t!("versions.content_removed_toast").to_string(),
                );
            }
            Ok(Ok(Err(err))) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            _ => {}
        });
    })
    .detach();
}

/// 批量导入本地文件入库全局 CAS 并硬链接挂载至目标实例。
pub(crate) fn import_local_files(
    cx: &mut App,
    instance_id: String,
    paths: Vec<PathBuf>,
    active_filter: ResourceFilterKind,
) {
    if paths.is_empty() {
        return;
    }
    let (layout, resources) = {
        let app = cx.global::<AppState>();
        (app.config.storage_layout(), app.resources.clone())
    };
    let id_for_refresh = instance_id.clone();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<(usize, Option<String>)> {
            let mgr = ResourceManager::open(layout)?;
            let mut imported = 0usize;
            let mut first_err = None;
            for path in paths {
                let file_name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "resource.jar".to_owned());
                let res = mgr.ingest_file(&path, None).and_then(|(blob, _)| {
                    let kind = infer_import_kind(blob.metadata.kind, &file_name, active_filter);
                    mgr.install_from_blob(&instance_id, &blob.hashes.sha256, &file_name, kind)
                });
                match res {
                    Ok(_) => imported += 1,
                    Err(err) => {
                        if first_err.is_none() {
                            first_err = Some(err.to_string());
                        }
                    }
                }
            }
            Ok((imported, first_err))
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok((count, err)))) => {
                if count > 0 {
                    sync_and_load_instance(cx, id_for_refresh);
                    if resources.read(cx).library_drawer_open {
                        search_global_blobs(cx, BlobSearchQuery::default());
                    }
                    AppState::push_toast(
                        cx,
                        ToastKind::Success,
                        t!("versions.content_imported_toast", count = count).to_string(),
                    );
                }
                if let Some(msg) = err {
                    AppState::push_toast(cx, ToastKind::Error, msg);
                }
            }
            Ok(Ok(Err(err))) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            _ => {}
        });
    })
    .detach();
}

/// 从全局资源库一键复用指定 `sha256` 到目标实例。
pub(crate) fn install_from_global_blob(
    cx: &mut App,
    instance_id: String,
    sha256: String,
    file_name: String,
    display_name: String,
    kind: ResourceKind,
) {
    let layout = cx.global::<AppState>().config.storage_layout();
    let id_for_refresh = instance_id.clone();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            mgr.install_from_blob(&instance_id, &sha256, &file_name, kind)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(_))) => {
                sync_and_load_instance(cx, id_for_refresh);
                AppState::push_toast(
                    cx,
                    ToastKind::Success,
                    t!("versions.library_reused_toast", name = display_name).to_string(),
                );
            }
            Ok(Ok(Err(err))) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            _ => {}
        });
    })
    .detach();
}

/// 检索全局 CAS 资源库供一键复用抽屉展示，并缓存图标（优先已缓存 Modrinth 项目图标，缺失回退归档内嵌图）。
pub(crate) fn search_global_blobs(cx: &mut App, query: BlobSearchQuery) {
    let (layout, resources, remote_cache, image_cache) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            app.resources.clone(),
            app.remote_cache(),
            app.image_cache(),
        )
    };
    resources.update(cx, |s, cx| {
        s.library_loading = true;
        cx.notify();
    });
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            let blobs = mgr.search_global_blobs(&query)?;
            let refs: Vec<&IndexedBlob> = blobs.iter().collect();
            let icons =
                load_icons_for_blobs(&mgr, &refs, remote_cache.as_deref(), image_cache.as_deref());
            Ok((blobs, icons))
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            resources.update(cx, |s, cx| {
                s.library_loading = false;
                if let Ok(Ok(Ok((blobs, icons)))) = outcome {
                    s.global_blobs = blobs;
                    for (sha, icon) in icons {
                        s.icon_cache.insert_with_cx(sha, icon, cx);
                    }
                }
                cx.notify();
            });
        });
    })
    .detach();
}
