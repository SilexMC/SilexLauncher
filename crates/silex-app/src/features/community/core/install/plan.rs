//! 社区资源兼容版本选取与列表页一键安装计划调度。

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_content::modrinth::{
    ListVersionsQuery, ModrinthClient, ProjectType, ProjectVersion, VersionType,
};
use uuid::Uuid;

use crate::app::downloads::{ContentTaskSpec, DownloadStoreGlobal, DownloadTaskStage};
use crate::app::{AppState, ToastKind};
use crate::features::community::CommunityStoreGlobal;
use crate::features::community::core::install::exec::run_install_project_version_with_task;
use crate::features::community::core::model::target::{
    instance_loader_slug, resolve_install_target,
};
use crate::features::community::core::store::cache::{
    VERSIONS_CACHE_CATEGORY, VERSIONS_SOFT_TTL, cache_get_json, cache_put_json, versions_cache_key,
};
use crate::infra::runtime::TokioRuntime;

/// 根据目标实例的游戏版本与加载器，从项目版本列表中挑选最优兼容版本。
///
/// 优先级：通道 `Release > Beta > Alpha > Unknown`，同通道按 `date_published` 降序（最新优先）。
pub fn pick_best_compatible_version<'a>(
    versions: &'a [ProjectVersion],
    project_type: ProjectType,
    target_mc: &str,
    target_loader: Option<&str>,
) -> Option<&'a ProjectVersion> {
    let mc = target_mc.trim();
    if mc.is_empty() {
        return None;
    }
    let require_loader = matches!(project_type, ProjectType::Mod | ProjectType::Modpack);
    let loader_norm = target_loader
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);

    let mut candidates: Vec<&ProjectVersion> = versions
        .iter()
        .filter(|v| {
            let mc_ok = v
                .game_versions
                .iter()
                .any(|gv| gv.trim().eq_ignore_ascii_case(mc));
            if !mc_ok {
                return false;
            }
            if require_loader && let Some(ref want) = loader_norm {
                v.loaders
                    .iter()
                    .any(|ld| ld.trim().eq_ignore_ascii_case(want))
            } else {
                true
            }
        })
        .collect();

    candidates.sort_by(|a, b| {
        let rank = |vt: VersionType| match vt {
            VersionType::Release => 0u8,
            VersionType::Beta => 1u8,
            VersionType::Alpha => 2u8,
            VersionType::Unknown => 3u8,
        };
        rank(a.version_type)
            .cmp(&rank(b.version_type))
            .then_with(|| b.date_published.cmp(&a.date_published))
    });

    candidates.into_iter().next()
}

/// 列表页一键安装：立即登记下载任务与提示，按当前选定目标实例解析兼容版本并连同前置依赖一并安装。
pub(crate) fn quick_install_project(
    cx: &mut App,
    project_id: String,
    title: String,
    project_type: ProjectType,
) {
    let Some(target) = resolve_install_target(project_type, cx) else {
        return;
    };
    let instance_id = target.instance_id().to_owned();
    let (
        target_mc,
        target_loader,
        already_installing,
        http_client,
        mirror,
        remote_cache,
        modrinth,
        downloads,
    ) = {
        let app = cx.global::<AppState>();
        let modrinth = CommunityStoreGlobal::entity(cx);
        let ver = crate::features::instances::InstanceStoreGlobal::entity(cx).read(cx);
        let inst = ver
            .instances
            .iter()
            .find(|i| i.manifest.id == instance_id)
            .or_else(|| ver.active_instance());
        let (mc, loader) = match inst {
            Some(i) => (
                i.manifest.mc_version.clone(),
                instance_loader_slug(i.manifest.loader.kind).map(str::to_owned),
            ),
            None => (String::new(), None),
        };
        let busy = modrinth
            .read(cx)
            .install
            .installing_project_ids
            .contains(&project_id);
        (
            mc,
            loader,
            busy,
            app.http_client(),
            app.mirror_provider(),
            app.remote_cache(),
            modrinth,
            DownloadStoreGlobal::entity(cx),
        )
    };

    if already_installing {
        return;
    }

    let task_id = format!("mr-{}", Uuid::new_v4().simple());
    let cancel = downloads.update(cx, |s, cx| {
        s.register_content_task(
            ContentTaskSpec {
                id: task_id.clone(),
                label: title.clone(),
                stage: DownloadTaskStage::InstallingContent,
                project_id: Some(project_id.clone()),
                version_id: None,
                stage_detail: Some(t!("downloads.stage_resolving_version").to_string()),
            },
            cx,
        )
    });
    modrinth.update(cx, |s, cx| {
        s.install.installing = true;
        s.install.installing_project_ids.insert(project_id.clone());
        s.last_error = None;
        cx.notify();
    });
    AppState::set_home_activity_index(cx, 0);
    AppState::push_toast(
        cx,
        ToastKind::Info,
        format!("{}: {title}", t!("downloads.install_started")),
    );

    let vers_key = versions_cache_key(&project_id);
    let cached_fresh =
        match cache_get_json::<Vec<ProjectVersion>>(&remote_cache, &vers_key, VERSIONS_SOFT_TTL) {
            silex_content::cache::CacheLookup::Fresh(v) => Some(v),
            _ => None,
        };

    let pid_bg = project_id.clone();
    let cancel_for_list = cancel.clone();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        if let Some(versions) = cached_fresh {
            return Ok::<_, silex_content::ContentError>(versions);
        }
        let api = ModrinthClient::new(http_client).with_mirror_provider(mirror);
        let fetched = api
            .list_project_versions(&pid_bg, &ListVersionsQuery::default(), cancel_for_list)
            .await?;
        cache_put_json(&remote_cache, &vers_key, VERSIONS_CACHE_CATEGORY, &fetched);
        Ok(fetched)
    }) else {
        modrinth.update(cx, |s, cx| {
            s.install.installing_project_ids.remove(&project_id);
            s.install.installing = !s.install.installing_project_ids.is_empty();
            cx.notify();
        });
        downloads.update(cx, |s, cx| {
            s.fail_task(&task_id, t!("errors.runtime_unavailable").as_ref(), cx);
        });
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            let mut versions = match outcome {
                Ok(Ok(v)) => v,
                Ok(Err(err)) if err.is_cancelled() => {
                    modrinth.update(cx, |s, cx| {
                        s.install.installing_project_ids.remove(&project_id);
                        s.install.installing = !s.install.installing_project_ids.is_empty();
                        cx.notify();
                    });
                    downloads.update(cx, |s, cx| s.cancel_task(&task_id, cx));
                    return;
                }
                Ok(Err(err)) => {
                    modrinth.update(cx, |s, cx| {
                        s.install.installing_project_ids.remove(&project_id);
                        s.install.installing = !s.install.installing_project_ids.is_empty();
                        cx.notify();
                    });
                    downloads.update(cx, |s, cx| s.fail_task(&task_id, err.to_string(), cx));
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                    return;
                }
                Err(err) => {
                    modrinth.update(cx, |s, cx| {
                        s.install.installing_project_ids.remove(&project_id);
                        s.install.installing = !s.install.installing_project_ids.is_empty();
                        cx.notify();
                    });
                    downloads.update(cx, |s, cx| s.fail_task(&task_id, err.to_string(), cx));
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                    return;
                }
            };

            let best_idx = pick_best_compatible_version(
                &versions,
                project_type,
                &target_mc,
                target_loader.as_deref(),
            )
            .and_then(|best| {
                let ptr = std::ptr::from_ref(best);
                versions.iter().position(|v| std::ptr::eq(v, ptr))
            });

            let Some(idx) = best_idx else {
                let msg = t!(
                    "downloads.quick_install_no_compatible",
                    name = title,
                    mc = target_mc
                )
                .to_string();
                modrinth.update(cx, |s, cx| {
                    s.install.installing_project_ids.remove(&project_id);
                    s.install.installing = !s.install.installing_project_ids.is_empty();
                    cx.notify();
                });
                downloads.update(cx, |s, cx| s.fail_task(&task_id, msg.clone(), cx));
                AppState::push_toast(cx, ToastKind::Warning, msg);
                return;
            };
            let chosen = versions.swap_remove(idx);

            downloads.update(cx, |s, cx| {
                s.set_task_community_version(
                    &task_id,
                    Some(chosen.id.clone()),
                    Some(t!("downloads.stage_resolving_deps").to_string()),
                    cx,
                );
            });
            run_install_project_version_with_task(cx, title, chosen, target, task_id, cancel);
        });
    })
    .detach();
}
