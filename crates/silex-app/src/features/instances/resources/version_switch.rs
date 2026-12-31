//! 实例资源「切换小版本」与「点击名称跳转下载详情」异步动作。

use std::sync::Arc;

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_content::cache::RemoteCache;
use silex_content::modrinth::{
    HashAlgorithmKind, ListVersionsQuery, ModrinthClient, ModrinthInstaller, ProjectType,
    ProjectVersion, ResourceUpdateCandidate, strip_versions_changelog,
};
use silex_content::store::{ResourceKind, ResourceManager, SnapshotReason};
use silex_core::instance::LoaderKind;
use tokio_util::sync::CancellationToken;

use crate::app::downloads::DownloadCategory;
use crate::app::{AppState, ToastKind};
use crate::features::instances::resources::VersionSwitchModalState;
use crate::features::instances::resources::actions::sync_and_load_instance;
use crate::features::instances::resources::helpers::resource_display_name;
use crate::features::instances::{InstanceStoreGlobal, ResourcesStoreGlobal};
use crate::infra::runtime::TokioRuntime;

/// 结合本地负缓存按 SHA-512 反查 Modrinth 版本元数据，未命中时写入负缓存避免重复请求。
async fn lookup_version_by_hash_cached(
    api: &ModrinthClient,
    remote_cache: Option<Arc<RemoteCache>>,
    hash: String,
) -> silex_content::Result<Option<ProjectVersion>> {
    if let Some(cache) = remote_cache.as_ref().map(Arc::clone) {
        let h = hash.clone();
        let known_miss =
            tokio::task::spawn_blocking(move || cache.is_hash_miss("sha512", &h).unwrap_or(false))
                .await
                .unwrap_or(false);
        if known_miss {
            return Ok(None);
        }
    }
    let res = api
        .get_version_by_hash(&hash, HashAlgorithmKind::Sha512, CancellationToken::new())
        .await?;
    if res.is_none()
        && let Some(cache) = remote_cache
    {
        drop(
            tokio::task::spawn_blocking(move || {
                if let Err(err) = cache.put_hash_misses_batch("sha512", &[hash]) {
                    tracing::debug!(error = %err, "写入版本切换 hash 负缓存失败");
                }
            })
            .await,
        );
    }
    Ok(res)
}

/// 点击实例内容行中的「切换版本」图标，弹出模态窗并拉取同 MC 版本/加载器的所有可用版本。
pub(in crate::features::instances) fn open_version_switch_modal(cx: &mut App, relative_path: &str) {
    let Some((instance_id, mc_version, loader_kind)) = InstanceStoreGlobal::entity(cx)
        .read(cx)
        .editing_instance()
        .map(|i| {
            (
                i.manifest.id.clone(),
                i.manifest.mc_version.clone(),
                i.manifest.loader.kind,
            )
        })
    else {
        return;
    };
    let resources = ResourcesStoreGlobal::entity(cx);
    let Some(view) = resources
        .read(cx)
        .active
        .items
        .iter()
        .find(|v| v.reference.relative_path == relative_path)
        .cloned()
    else {
        return;
    };
    let (http_client, mirror, remote_cache) = {
        let app = cx.global::<AppState>();
        (app.http_client(), app.mirror_provider(), app.remote_cache())
    };
    let display_name = resource_display_name(&view);
    let initial_version_id = view
        .blob
        .as_ref()
        .and_then(|b| b.modrinth_version_id.clone());
    let initial_project_id = view
        .blob
        .as_ref()
        .and_then(|b| b.modrinth_project_id.clone());
    let need_version_id = initial_version_id.is_none();
    let sha512 = if initial_project_id.is_none() || need_version_id {
        view.blob.as_ref().map(|b| b.hashes.sha512.clone())
    } else {
        None
    };
    let kind = view.reference.kind;
    let mc_version_for_query = mc_version.clone();

    resources.update(cx, |s, cx| {
        s.updates.version_switch = Some(VersionSwitchModalState {
            instance_id,
            mc_version,
            display_name,
            view,
            current_version_id: initial_version_id,
            versions: Vec::new(),
            selected_index: None,
            loading: true,
            switching: false,
            error: None,
        });
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let api = ModrinthClient::new(http_client).with_mirror_provider(mirror);

        let mut project_id = initial_project_id;
        let mut resolved_ver_id = None;
        if let Some(hash) = sha512
            && let Some(matched) = lookup_version_by_hash_cached(&api, remote_cache, hash).await?
        {
            if project_id.is_none() {
                project_id = Some(matched.project_id);
            }
            if need_version_id {
                resolved_ver_id = Some(matched.id);
            }
        }

        let Some(pid) = project_id else {
            return Ok::<(Option<String>, Vec<ProjectVersion>), silex_content::ContentError>((
                None,
                Vec::new(),
            ));
        };

        let mut loaders = Vec::new();
        if matches!(kind, ResourceKind::Mod) {
            match loader_kind {
                LoaderKind::Fabric => loaders.push("fabric".to_owned()),
                LoaderKind::NeoForge => loaders.push("neoforge".to_owned()),
                LoaderKind::Forge => loaders.push("forge".to_owned()),
                _ => {}
            }
        }
        let query = ListVersionsQuery {
            loaders,
            game_versions: vec![mc_version_for_query],
            featured: None,
            include_changelog: Some(false),
        };
        let mut versions = api
            .list_project_versions(&pid, &query, CancellationToken::new())
            .await?;
        strip_versions_changelog(&mut versions);
        Ok((resolved_ver_id, versions))
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            resources.update(cx, |s, cx| {
                let Some(modal) = &mut s.updates.version_switch else {
                    return;
                };
                modal.loading = false;
                match outcome {
                    Ok(Ok((cur_id, versions))) => {
                        if let Some(id) = cur_id {
                            modal.current_version_id = Some(id);
                        }
                        if versions.is_empty() {
                            modal.error = Some(t!("versions.switch_ver_none_found").to_string());
                        } else {
                            let default_idx = modal
                                .current_version_id
                                .as_deref()
                                .and_then(|id| versions.iter().position(|v| v.id == id))
                                .or(Some(0));
                            modal.selected_index = default_idx;
                            modal.versions = versions;
                        }
                    }
                    Ok(Err(err)) => modal.error = Some(err.to_string()),
                    Err(err) => modal.error = Some(err.to_string()),
                }
                cx.notify();
            });
        });
    })
    .detach();
}

/// 确认切换至弹窗中选中的目标版本（复用写时复制替换逻辑，不污染其他实例）。
pub(in crate::features::instances) fn apply_version_switch(cx: &mut App) {
    let (http_client, layout, resources) = {
        let app = cx.global::<AppState>();
        (
            app.http_client(),
            app.config.storage_layout(),
            ResourcesStoreGlobal::entity(cx),
        )
    };

    let prepared = {
        let st = resources.read(cx);
        let Some(modal) = &st.updates.version_switch else {
            return;
        };
        if modal.switching || modal.loading {
            return;
        }
        let Some(selected_idx) = modal.selected_index else {
            return;
        };
        let Some(target_ver) = modal.versions.get(selected_idx).cloned() else {
            return;
        };
        if modal.current_version_id.as_deref() == Some(target_ver.id.as_str()) {
            return;
        }
        let Some(target_file) = target_ver
            .files
            .iter()
            .find(|f| f.primary)
            .or_else(|| target_ver.files.first())
            .cloned()
        else {
            return;
        };
        let Some(current_blob) = modal.view.blob.clone() else {
            return;
        };
        (
            modal.instance_id.clone(),
            modal.display_name.clone(),
            ResourceUpdateCandidate {
                reference: modal.view.reference.clone(),
                current_blob,
                latest_version: target_ver,
                latest_file: target_file,
            },
        )
    };

    let (instance_id, display_name, candidate) = prepared;

    resources.update(cx, |s, cx| {
        if let Some(modal) = &mut s.updates.version_switch {
            modal.switching = true;
            modal.error = None;
        }
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let mgr = ResourceManager::open(layout)?;
        // 切换版本前自动创建实例快照，保障可一键无损回滚
        mgr.create_instance_snapshot(&instance_id, SnapshotReason::VersionSwitch)?;
        let installer = ModrinthInstaller::new(ModrinthClient::new(http_client), mgr);
        installer
            .apply_update(&candidate, CancellationToken::new())
            .await?;
        Ok::<(String, String, String, String), silex_content::ContentError>((
            instance_id,
            display_name,
            candidate.reference.relative_path,
            candidate.latest_version.version_number,
        ))
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok((instance_id, display_name, rel_path, target_ver_num))) => {
                resources.update(cx, |s, cx| {
                    s.updates.version_switch = None;
                    s.updates
                        .candidates
                        .retain(|cand| cand.reference.relative_path != rel_path);
                    cx.notify();
                });
                sync_and_load_instance(cx, instance_id);
                AppState::push_toast(
                    cx,
                    ToastKind::Success,
                    t!(
                        "versions.switch_ver_done_toast",
                        name = display_name,
                        version = target_ver_num
                    )
                    .to_string(),
                );
            }
            other => {
                let err_msg = match other {
                    Ok(Err(err)) => err.to_string(),
                    Err(err) => err.to_string(),
                    Ok(Ok(_)) => return,
                };
                resources.update(cx, |s, cx| {
                    if let Some(modal) = &mut s.updates.version_switch {
                        modal.switching = false;
                        modal.error = Some(err_msg);
                    }
                    cx.notify();
                });
            }
        });
    })
    .detach();
}

/// 点击实例内容行中的项目名称，直接跳转到下载页该项目的详情页。
pub(in crate::features::instances) fn open_resource_in_downloads(
    cx: &mut App,
    relative_path: &str,
) {
    let lookup = {
        let res = ResourcesStoreGlobal::entity(cx).read(cx);
        let Some(view) = res
            .active
            .items
            .iter()
            .find(|v| v.reference.relative_path == relative_path)
        else {
            return;
        };
        let (category, project_type) = match view.reference.kind {
            ResourceKind::Mod => (DownloadCategory::Mods, ProjectType::Mod),
            ResourceKind::ResourcePack => {
                (DownloadCategory::Resourcepacks, ProjectType::ResourcePack)
            }
            ResourceKind::ShaderPack => (DownloadCategory::Shaders, ProjectType::Shader),
            _ => (DownloadCategory::Mods, ProjectType::Mod),
        };
        let project_id = view
            .blob
            .as_ref()
            .and_then(|b| b.modrinth_project_id.clone());
        let sha512 = if project_id.is_none() {
            view.blob.as_ref().map(|b| b.hashes.sha512.clone())
        } else {
            None
        };
        (category, project_type, project_id, sha512)
    };

    let (category, project_type, project_id, sha512) = lookup;
    if let Some(project_id) = project_id {
        AppState::open_community_project(cx, category, project_type, project_id);
        return;
    }

    let Some(sha512) = sha512 else {
        AppState::push_toast(
            cx,
            ToastKind::Info,
            t!("versions.resource_not_linked_modrinth").to_string(),
        );
        return;
    };

    let (http_client, mirror, remote_cache) = {
        let app = cx.global::<AppState>();
        (app.http_client(), app.mirror_provider(), app.remote_cache())
    };
    let Some(task) = TokioRuntime::spawn(cx, async move {
        let api = ModrinthClient::new(http_client).with_mirror_provider(mirror);
        lookup_version_by_hash_cached(&api, remote_cache, sha512).await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Some(ver))) => {
                AppState::open_community_project(cx, category, project_type, ver.project_id);
            }
            Ok(Ok(None)) => {
                AppState::push_toast(
                    cx,
                    ToastKind::Info,
                    t!("versions.resource_modrinth_not_found").to_string(),
                );
            }
            Ok(Err(err)) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            Err(err) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
        });
    })
    .detach();
}
