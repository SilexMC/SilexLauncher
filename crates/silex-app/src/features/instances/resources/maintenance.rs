//! Modrinth 更新检查与写时复制批量/单项应用动作。

pub(in crate::features::instances) use super::maintenance_ops::{
    delete_instance_snapshot, rollback_instance_snapshot,
};
pub(crate) use super::maintenance_ops::{refresh_library_stats, run_garbage_collection};

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_content::modrinth::{
    ModrinthClient, ModrinthInstaller, ResourceUpdateCandidate, UpdateDependencyPlan,
};
use silex_content::store::{ResourceManager, SnapshotReason};
use silex_core::instance::{InstanceManager, LoaderKind};
use silex_core::net::{HttpClientOptions, build_http_client};
use tokio_util::sync::CancellationToken;

use crate::app::{AppState, ToastKind};
use crate::features::instances::resources::actions::sync_and_load_instance;
use crate::infra::runtime::TokioRuntime;
use crate::infra::runtime::throttle::{
    DEFAULT_MAX_BATCH_SIZE, DEFAULT_THROTTLE_INTERVAL, throttled_channel,
};

/// 批量检查实例内 Modrinth 资源的可用更新。
pub(in crate::features::instances) fn check_instance_updates(cx: &mut App, instance_id: String) {
    let (config, resources) = {
        let app = cx.global::<AppState>();
        (
            app.config.clone(),
            crate::features::instances::ResourcesStoreGlobal::entity(cx),
        )
    };
    let layout = config.storage_layout();
    resources.update(cx, |s, cx| {
        s.updates.checking = true;
        s.maintenance.last_error = None;
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let record = InstanceManager::new(layout.clone()).get(&instance_id)?;
        let loader_str = match record.manifest.loader.kind {
            LoaderKind::Fabric => Some("fabric"),
            LoaderKind::NeoForge => Some("neoforge"),
            LoaderKind::Forge => Some("forge"),
            _ => None,
        };
        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        let mgr = ResourceManager::open(layout)?;
        let installer = ModrinthInstaller::new(ModrinthClient::new(client), mgr);
        let candidates = installer
            .check_instance_updates(
                &instance_id,
                None,
                &record.manifest.mc_version,
                loader_str,
                CancellationToken::new(),
            )
            .await?;
        let dep_plan = if candidates.is_empty() {
            None
        } else {
            match installer
                .plan_update_dependencies(
                    &instance_id,
                    &candidates,
                    &record.manifest.mc_version,
                    loader_str,
                    CancellationToken::new(),
                )
                .await
            {
                Ok(plan) => Some(plan),
                Err(err) => {
                    tracing::warn!(%err, %instance_id, "pre-update dependency precheck failed");
                    None
                }
            }
        };
        Ok::<
            (Vec<ResourceUpdateCandidate>, Option<UpdateDependencyPlan>),
            silex_content::ContentError,
        >((candidates, dep_plan))
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            let mut found_count = None;
            resources.update(cx, |s, cx| {
                s.updates.checking = false;
                match outcome {
                    Ok(Ok((candidates, dep_plan))) => {
                        found_count = Some(candidates.len());
                        s.updates.candidates = candidates;
                        s.updates.dep_plan = dep_plan;
                    }
                    Ok(Err(err)) => s.maintenance.last_error = Some(err.to_string()),
                    Err(err) => s.maintenance.last_error = Some(err.to_string()),
                }
                cx.notify();
            });
            if let Some(count) = found_count {
                let msg = if count == 0 {
                    t!("versions.updates_up_to_date").to_string()
                } else {
                    t!("versions.updates_found_toast", count = count).to_string()
                };
                AppState::push_toast(cx, ToastKind::Info, msg);
            }
        });
    })
    .detach();
}

/// 更新单条指定的 Modrinth 资源（写时复制替换，不污染其他实例）。
pub(in crate::features::instances) fn apply_single_update(
    cx: &mut App,
    instance_id: String,
    candidate: ResourceUpdateCandidate,
) {
    let (config, resources) = {
        let app = cx.global::<AppState>();
        (
            app.config.clone(),
            crate::features::instances::ResourcesStoreGlobal::entity(cx),
        )
    };
    {
        let st = resources.read(cx);
        if st.updates.updating || st.updates.updating_single_path.is_some() {
            return;
        }
    }

    let rel_path = candidate.reference.relative_path.clone();
    let layout = config.storage_layout();
    resources.update(cx, |s, cx| {
        s.updates.updating_single_path = Some(rel_path.clone());
        s.maintenance.last_error = None;
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        let mgr = ResourceManager::open(layout)?;
        let installer = ModrinthInstaller::new(ModrinthClient::new(client), mgr);
        installer
            .apply_update(&candidate, CancellationToken::new())
            .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            resources.update(cx, |s, cx| {
                s.updates.updating_single_path = None;
                match &outcome {
                    Ok(Ok(_)) => {
                        s.updates
                            .candidates
                            .retain(|cand| cand.reference.relative_path != rel_path);
                    }
                    Ok(Err(err)) => s.maintenance.last_error = Some(err.to_string()),
                    Err(err) => s.maintenance.last_error = Some(err.to_string()),
                }
                cx.notify();
            });
            match outcome {
                Ok(Ok(_)) => {
                    sync_and_load_instance(cx, instance_id);
                    AppState::push_toast(
                        cx,
                        ToastKind::Success,
                        t!("versions.updates_applied_toast", count = 1).to_string(),
                    );
                }
                Ok(Err(err)) => {
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                }
                _ => {}
            }
        });
    })
    .detach();
}

/// 批量应用已检测到的 Modrinth 更新（写时复制替换，不污染其他实例）。
pub(in crate::features::instances) fn apply_instance_updates(cx: &mut App, instance_id: String) {
    let (config, resources) = {
        let app = cx.global::<AppState>();
        (
            app.config.clone(),
            crate::features::instances::ResourcesStoreGlobal::entity(cx),
        )
    };
    let (candidates, dep_plan) = {
        let st = resources.read(cx);
        if st.updates.updating
            || st.updates.updating_single_path.is_some()
            || st.maintenance.rolling_back
            || st.updates.candidates.is_empty()
        {
            return;
        }
        (st.updates.candidates.clone(), st.updates.dep_plan.clone())
    };

    let layout = config.storage_layout();
    let inst_id_for_task = instance_id.clone();
    resources.update(cx, |s, cx| {
        s.updates.updating = true;
        s.maintenance.last_error = None;
        cx.notify();
    });

    let (tx, mut rx) = throttled_channel::<String>(128);
    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&HttpClientOptions::from_app_config(&config))?;
        let mgr = ResourceManager::open(layout)?;
        // 批量更新前自动创建实例快照，保障可一键无损回滚
        mgr.create_instance_snapshot(&inst_id_for_task, SnapshotReason::BatchUpdate)?;
        let installer = ModrinthInstaller::new(ModrinthClient::new(client), mgr);

        let mut installed_deps = 0usize;
        if let Some(plan) = dep_plan.as_ref()
            && !plan.missing_dependencies.is_empty()
        {
            let deps = installer
                .install_update_dependencies(&inst_id_for_task, plan, CancellationToken::new())
                .await?;
            installed_deps = deps.len();
            for item in &deps {
                let _ = tx.try_send(item.file_name.clone());
            }
        }

        let mut updated = 0usize;
        for cand in &candidates {
            let _ = installer
                .apply_update(cand, CancellationToken::new())
                .await?;
            updated += 1;
            let _ = tx.try_send(cand.latest_file.filename.clone());
        }
        Ok::<(usize, usize), silex_content::ContentError>((updated, installed_deps))
    }) else {
        return;
    };

    let resources_for_pump = resources.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let executor = cx.background_executor().clone();
        while let Some(_batch) = rx
            .recv_batch(&executor, DEFAULT_THROTTLE_INTERVAL, DEFAULT_MAX_BATCH_SIZE)
            .await
        {
            cx.update(|cx| {
                resources_for_pump.update(cx, |_, cx| cx.notify());
            });
        }
    })
    .detach();

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            resources.update(cx, |s, cx| {
                s.updates.updating = false;
                if matches!(outcome, Ok(Ok(_))) {
                    s.updates.candidates.clear();
                    s.updates.dep_plan = None;
                } else if let Ok(Err(err)) = &outcome {
                    s.maintenance.last_error = Some(err.to_string());
                }
                cx.notify();
            });
            match outcome {
                Ok(Ok((count, deps_count))) => {
                    sync_and_load_instance(cx, instance_id);
                    let msg = if deps_count > 0 {
                        t!(
                            "versions.updates_applied_with_deps_toast",
                            count = count,
                            deps = deps_count
                        )
                        .to_string()
                    } else {
                        t!("versions.updates_applied_toast", count = count).to_string()
                    };
                    AppState::push_toast(cx, ToastKind::Success, msg);
                }
                Ok(Err(err)) => {
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                }
                _ => {}
            }
        });
    })
    .detach();
}
