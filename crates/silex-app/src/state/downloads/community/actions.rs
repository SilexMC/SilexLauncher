//! Modrinth 搜索、分页、项目详情与前置依赖预检异步动作。

use gpui_kit::{App, AsyncApp};
use silex_content::modrinth::{
    InstallTarget, ListVersionsQuery, ModrinthClient, ModrinthInstallOptions, ModrinthInstaller,
    ProjectType, ProjectVersion,
};
use silex_content::store::ResourceManager;
use silex_core::net::{HttpClientOptions, build_http_client};
use tokio_util::sync::CancellationToken;

use crate::runtime::TokioRuntime;
use crate::state::AppState;
use crate::state::downloads::community::helpers::{
    group_versions_by_mc, instance_loader_slug, prioritize_groups_for_target,
};

/// 切换 Modrinth 项目类型并立即发起首屏检索。
pub(crate) fn switch_project_type_and_search(cx: &mut App, project_type: ProjectType) {
    let modrinth = cx.global::<AppState>().community.clone();
    modrinth.update(cx, |s, cx| s.set_project_type(project_type, cx));
    search_projects(cx, true);
}

/// 跳转到指定分页偏移量并重新发起检索。
pub(crate) fn search_page(cx: &mut App, offset: u32) {
    let modrinth = cx.global::<AppState>().community.clone();
    modrinth.update(cx, |s, cx| {
        s.offset = offset;
        cx.notify();
    });
    search_projects(cx, false);
}

/// 异步搜索 Modrinth 社区资源（自动取消前次在途搜索）。
pub(crate) fn search_projects(cx: &mut App, reset_offset: bool) {
    let (config, modrinth) = {
        let app = cx.global::<AppState>();
        (app.config.clone(), app.community.clone())
    };
    let cancel = CancellationToken::new();
    let (query, seq) = modrinth.update(cx, |s, cx| {
        if let Some(prev) = s.search_cancel.take() {
            prev.cancel();
        }
        if reset_offset {
            s.offset = 0;
        }
        s.search_seq = s.search_seq.wrapping_add(1);
        let seq = s.search_seq;
        s.loaded_project_type = Some(s.project_type);
        s.search_cancel = Some(cancel.clone());
        s.searching = true;
        s.last_error = None;
        cx.notify();
        (s.build_search_query(), seq)
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        ModrinthClient::new(client).search(&query, cancel).await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            modrinth.update(cx, |s, cx| {
                if s.search_seq != seq {
                    return;
                }
                s.searching = false;
                s.search_cancel = None;
                match outcome {
                    Ok(Ok(res)) => {
                        s.total_hits = res.total_hits;
                        s.offset = res.offset;
                        s.hits = res.hits;
                    }
                    Ok(Err(err)) if err.is_cancelled() => {}
                    Ok(Err(err)) => s.last_error = Some(err.to_string()),
                    Err(err) => s.last_error = Some(err.to_string()),
                }
                cx.notify();
            });
        });
    })
    .detach();
}

/// 打开指定项目的详情与全量版本列表（按 MC 版本分组并自动展开首组或当前筛选版本组）。
pub(crate) fn open_project_detail(cx: &mut App, project_id: String) {
    let (config, modrinth, instances) = {
        let app = cx.global::<AppState>();
        (
            app.config.clone(),
            app.community.clone(),
            app.instances.clone(),
        )
    };
    let cancel = CancellationToken::new();
    let (preferred_mc, preferred_loader, project_type, seq) = modrinth.update(cx, |s, cx| {
        if let Some(prev) = s.detail_cancel.take() {
            prev.cancel();
        }
        s.detail_seq = s.detail_seq.wrapping_add(1);
        let seq = s.detail_seq;
        s.detail_cancel = Some(cancel.clone());
        s.detail_loading = true;
        s.selected_project = None;
        s.selected_versions.clear();
        s.dependency_projects.clear();
        s.expanded_version_groups.clear();
        s.dep_section_overrides.clear();
        s.detail_version_filter = super::DetailVersionFilter::All;
        s.dependency_plan = None;
        s.planned_version_id = None;
        s.last_error = None;
        cx.notify();
        (s.game_version.clone(), s.loader.clone(), s.project_type, seq)
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        let api = ModrinthClient::new(client);
        let detail = api.get_project(&project_id, cancel.clone()).await?;
        let versions = api
            .list_project_versions(&project_id, &ListVersionsQuery::default(), cancel.clone())
            .await?;

        let mut dep_ids = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for ver in &versions {
            for dep in &ver.dependencies {
                if matches!(
                    dep.dependency_type,
                    silex_content::modrinth::DependencyType::Required
                        | silex_content::modrinth::DependencyType::Optional
                ) && let Some(pid) = dep
                    .project_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    && seen.insert(pid.to_owned())
                {
                    dep_ids.push(pid.to_owned());
                }
            }
        }
        let dep_projects = if dep_ids.is_empty() {
            Vec::new()
        } else {
            api.get_projects(&dep_ids, cancel).await.unwrap_or_default()
        };

        Ok::<_, silex_content::ContentError>((detail, versions, dep_projects))
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            modrinth.update(cx, |s, cx| {
                if s.detail_seq != seq {
                    return;
                }
                s.detail_loading = false;
                s.detail_cancel = None;
                match outcome {
                    Ok(Ok((detail, versions, dep_projects))) => {
                        let (target_mc, target_loader) = if project_type == ProjectType::Modpack {
                            (preferred_mc.clone(), preferred_loader.clone())
                        } else {
                            let ver_store = instances.read(cx);
                            let target_inst = s
                                .target_instance_id
                                .as_deref()
                                .and_then(|id| {
                                    ver_store.instances.iter().find(|i| i.manifest.id == id)
                                })
                                .or_else(|| ver_store.active_instance());
                            match target_inst {
                                Some(inst) => (
                                    Some(inst.manifest.mc_version.clone()),
                                    instance_loader_slug(inst.manifest.loader.kind)
                                        .map(str::to_owned),
                                ),
                                None => (preferred_mc.clone(), preferred_loader.clone()),
                            }
                        };
                        let mut groups = group_versions_by_mc(&versions, project_type);
                        prioritize_groups_for_target(
                            &mut groups,
                            project_type,
                            target_mc.as_deref(),
                            target_loader.as_deref(),
                        );
                        let auto_expand = groups.first().map(|g| g.key.clone());
                        s.expanded_version_groups.clear();
                        if let Some(key) = auto_expand {
                            s.expanded_version_groups.insert(key);
                        }
                        s.dependency_projects = dep_projects
                            .into_iter()
                            .map(|p| (p.id.clone(), p))
                            .collect();
                        s.selected_project = Some(detail);
                        s.selected_versions = versions;
                    }
                    Ok(Err(err)) if err.is_cancelled() => {}
                    Ok(Err(err)) => s.last_error = Some(err.to_string()),
                    Err(err) => s.last_error = Some(err.to_string()),
                }
                cx.notify();
            });
        });
    })
    .detach();
}

/// 预解析指定 Modrinth 版本所需的 `required` 前置依赖。
pub(crate) fn plan_version_dependencies(
    cx: &mut App,
    version: ProjectVersion,
    target: InstallTarget,
) {
    let (config, modrinth) = {
        let app = cx.global::<AppState>();
        (app.config.clone(), app.community.clone())
    };
    let layout = config.storage_layout();
    let (game_version, loader) = modrinth.update(cx, |s, cx| {
        s.planning_deps = true;
        s.dependency_plan = None;
        s.planned_version_id = Some(version.id.clone());
        s.last_error = None;
        cx.notify();
        let gv = s
            .game_version
            .clone()
            .or_else(|| version.game_versions.first().cloned());
        let ld = s
            .loader
            .clone()
            .or_else(|| version.loaders.first().cloned());
        (gv, ld)
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        let mgr = ResourceManager::open(layout)?;
        let installer = ModrinthInstaller::new(ModrinthClient::new(client), mgr);
        let opts = ModrinthInstallOptions {
            game_version,
            loader,
            resolve_required_dependencies: true,
            lookup_existing_hashes_online: true,
        };
        installer
            .plan_dependencies(&version, &target, &opts, CancellationToken::new())
            .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            modrinth.update(cx, |s, cx| {
                s.planning_deps = false;
                match outcome {
                    Ok(Ok(plan)) => s.dependency_plan = Some(plan),
                    Ok(Err(err)) => s.last_error = Some(err.to_string()),
                    Err(err) => s.last_error = Some(err.to_string()),
                }
                cx.notify();
            });
        });
    })
    .detach();
}
