//! 实例资源「切换小版本」与「点击名称跳转下载详情」异步动作。

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_content::modrinth::{
    HashAlgorithmKind, ListVersionsQuery, ModrinthClient, ModrinthInstaller, ProjectType,
    ProjectVersion, ResourceUpdateCandidate, strip_versions_changelog,
};
use silex_content::store::{InstanceResourceView, ResourceKind, ResourceManager, SnapshotReason};
use silex_core::instance::LoaderKind;
use silex_core::net::{HttpClientOptions, build_http_client};
use tokio_util::sync::CancellationToken;

use crate::features::downloads::DownloadCategory;
use crate::features::instances::resources::VersionSwitchModalState;
use crate::features::instances::resources::actions::sync_and_load_instance;
use crate::features::instances::resources::helpers::resource_display_name;
use crate::infra::runtime::TokioRuntime;
use crate::state::downloads::community::actions as community_actions;
use crate::state::{AppState, NavRoute, ToastKind};

/// 点击实例内容行中的「切换版本」图标，弹出模态窗并拉取同 MC 版本/加载器的所有可用版本。
pub(crate) fn open_version_switch_modal(
    cx: &mut App,
    instance_id: String,
    mc_version: String,
    loader_kind: LoaderKind,
    view: InstanceResourceView,
) {
    let (http_client, mirror, remote_cache, resources) = {
        let app = cx.global::<AppState>();
        (
            app.http_client(),
            app.mirror_provider(),
            app.remote_cache(),
            crate::features::instances::ResourcesStoreGlobal::entity(cx),
        )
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
    let sha512 = view.blob.as_ref().map(|b| b.hashes.sha512.clone());
    let kind = view.reference.kind;

    resources.update(cx, |s, cx| {
        s.version_switch = Some(VersionSwitchModalState {
            instance_id: instance_id.clone(),
            mc_version: mc_version.clone(),
            display_name,
            view,
            current_version_id: initial_version_id.clone(),
            versions: Vec::new(),
            selected_version_id: initial_version_id.clone(),
            loading: true,
            switching: false,
            error: None,
        });
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let api = ModrinthClient::new(http_client).with_mirror_provider(mirror);
        let cancel = CancellationToken::new();

        let mut project_id = initial_project_id;
        let mut current_ver_id = initial_version_id;
        if (project_id.is_none() || current_ver_id.is_none())
            && let Some(hash) = sha512.as_deref()
        {
            let known_miss = if let Some(cache) = remote_cache.clone() {
                let h = hash.to_owned();
                tokio::task::spawn_blocking(move || {
                    cache.is_hash_miss("sha512", &h).unwrap_or(false)
                })
                .await
                .unwrap_or(false)
            } else {
                false
            };
            if !known_miss {
                match api
                    .get_version_by_hash(hash, HashAlgorithmKind::Sha512, cancel.clone())
                    .await?
                {
                    Some(matched) => {
                        if project_id.is_none() {
                            project_id = Some(matched.project_id);
                        }
                        if current_ver_id.is_none() {
                            current_ver_id = Some(matched.id);
                        }
                    }
                    None => {
                        if let Some(cache) = remote_cache.clone() {
                            let h = hash.to_owned();
                            let _ = tokio::task::spawn_blocking(move || {
                                let _ = cache.put_hash_misses_batch("sha512", &[h]);
                            })
                            .await;
                        }
                    }
                }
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
            game_versions: vec![mc_version],
            featured: None,
            include_changelog: Some(false),
        };
        let mut versions = api.list_project_versions(&pid, &query, cancel).await?;
        strip_versions_changelog(&mut versions);
        Ok((current_ver_id, versions))
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            resources.update(cx, |s, cx| {
                let Some(modal) = &mut s.version_switch else {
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
                            let default_sel = modal
                                .current_version_id
                                .clone()
                                .filter(|id| versions.iter().any(|v| &v.id == id))
                                .or_else(|| versions.first().map(|v| v.id.clone()));
                            modal.selected_version_id = default_sel;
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
pub(crate) fn apply_version_switch(cx: &mut App) {
    let (config, resources) = {
        let app = cx.global::<AppState>();
        (
            app.config.clone(),
            crate::features::instances::ResourcesStoreGlobal::entity(cx),
        )
    };

    let prepared = {
        let st = resources.read(cx);
        let Some(modal) = &st.version_switch else {
            return;
        };
        if modal.switching || modal.loading {
            return;
        }
        let Some(selected_id) = modal.selected_version_id.as_deref() else {
            return;
        };
        if modal.current_version_id.as_deref() == Some(selected_id) {
            return;
        }
        let Some(target_ver) = modal.versions.iter().find(|v| v.id == selected_id).cloned() else {
            return;
        };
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
            target_ver.version_number.clone(),
            ResourceUpdateCandidate {
                reference: modal.view.reference.clone(),
                current_blob,
                latest_version: target_ver,
                latest_file: target_file,
            },
        )
    };

    let (instance_id, display_name, target_ver_num, candidate) = prepared;
    let rel_path = candidate.reference.relative_path.clone();
    let layout = config.storage_layout();

    resources.update(cx, |s, cx| {
        if let Some(modal) = &mut s.version_switch {
            modal.switching = true;
            modal.error = None;
        }
        cx.notify();
    });

    let inst_id_for_task = instance_id.clone();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        let mgr = ResourceManager::open(layout)?;
        // 切换版本前自动创建实例快照，保障可一键无损回滚
        mgr.create_instance_snapshot(&inst_id_for_task, SnapshotReason::VersionSwitch)?;
        let installer = ModrinthInstaller::new(ModrinthClient::new(client), mgr);
        installer
            .apply_update(&candidate, CancellationToken::new())
            .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(_)) => {
                resources.update(cx, |s, cx| {
                    s.version_switch = None;
                    s.updates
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
            Ok(Err(err)) => {
                resources.update(cx, |s, cx| {
                    if let Some(modal) = &mut s.version_switch {
                        modal.switching = false;
                        modal.error = Some(err.to_string());
                    }
                    cx.notify();
                });
            }
            Err(err) => {
                resources.update(cx, |s, cx| {
                    if let Some(modal) = &mut s.version_switch {
                        modal.switching = false;
                        modal.error = Some(err.to_string());
                    }
                    cx.notify();
                });
            }
        });
    })
    .detach();
}

/// 点击实例内容行中的项目名称，直接跳转到下载页该项目的详情页。
pub(crate) fn open_resource_in_downloads(cx: &mut App, view: InstanceResourceView) {
    let (category, project_type) = match view.reference.kind {
        ResourceKind::Mod => (DownloadCategory::Mods, ProjectType::Mod),
        ResourceKind::ResourcePack => (DownloadCategory::Resourcepacks, ProjectType::ResourcePack),
        ResourceKind::ShaderPack => (DownloadCategory::Shaders, ProjectType::Shader),
        _ => (DownloadCategory::Mods, ProjectType::Mod),
    };

    if let Some(project_id) = view
        .blob
        .as_ref()
        .and_then(|b| b.modrinth_project_id.clone())
    {
        jump_to_community_project(cx, category, project_type, project_id);
        return;
    }

    let Some(sha512) = view.blob.as_ref().map(|b| b.hashes.sha512.clone()) else {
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
        if let Some(cache) = remote_cache.clone() {
            let h = sha512.clone();
            let known_miss = tokio::task::spawn_blocking(move || {
                cache.is_hash_miss("sha512", &h).unwrap_or(false)
            })
            .await
            .unwrap_or(false);
            if known_miss {
                return Ok::<Option<ProjectVersion>, silex_content::ContentError>(None);
            }
        }

        let res = ModrinthClient::new(http_client)
            .with_mirror_provider(mirror)
            .get_version_by_hash(&sha512, HashAlgorithmKind::Sha512, CancellationToken::new())
            .await?;
        if res.is_none()
            && let Some(cache) = remote_cache
        {
            let _ = tokio::task::spawn_blocking(move || {
                let _ = cache.put_hash_misses_batch("sha512", &[sha512]);
            })
            .await;
        }
        Ok(res)
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Some(ver))) => {
                jump_to_community_project(cx, category, project_type, ver.project_id);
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

fn jump_to_community_project(
    cx: &mut App,
    category: DownloadCategory,
    project_type: ProjectType,
    project_id: String,
) {
    let (downloads, community) = {
        let app = cx.global::<AppState>();
        (
            crate::features::downloads::DownloadStoreGlobal::entity(cx),
            app.community.clone(),
        )
    };
    downloads.update(cx, |s, cx| s.set_category(category, cx));
    community.update(cx, |s, cx| s.set_project_type(project_type, cx));
    AppState::set_route(cx, NavRoute::Downloads);
    community_actions::open_project_detail(cx, project_id);
}
