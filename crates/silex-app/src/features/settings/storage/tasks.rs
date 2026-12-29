//! 设置页远程资源缓存统计查询与清空后台异步任务。

use gpui_kit::{App, AsyncApp, Entity};
use rust_i18n::t;

use crate::app::{AppState, ToastKind};
use crate::features::settings::SettingsPage;
use crate::infra::runtime::TokioRuntime;

/// 仅派发后台异步查询远程缓存统计任务（不立即借用 `page`，适用于 `SettingsPage::new` 初始化阶段）。
///
/// 返回 `true` 表示后台任务已成功派发，调用方可将 `remote_cache_loading` 设为 `true`。
pub(in crate::features::settings) fn spawn_remote_cache_stats_task(
    page: Entity<SettingsPage>,
    cx: &mut App,
) -> bool {
    let Some(cache) = cx.global::<AppState>().remote_cache() else {
        return false;
    };

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || cache.stats()).await
    }) else {
        return false;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            page.update(cx, |s, cx| {
                s.general.remote_cache_loading = false;
                match outcome {
                    Ok(Ok(Ok(stats))) => s.general.remote_cache_stats = Some(stats),
                    Ok(Ok(Err(err))) => {
                        tracing::warn!(%err, "failed to load remote cache stats");
                    }
                    Ok(Err(err)) | Err(err) => {
                        tracing::warn!(%err, "remote cache stats task failed");
                    }
                }
                cx.notify();
            });
        });
    })
    .detach();

    true
}

/// 异步刷新远程资源缓存占用统计。
pub(in crate::features::settings) fn refresh_remote_cache_stats(
    page: Entity<SettingsPage>,
    cx: &mut App,
) {
    let spawned = spawn_remote_cache_stats_task(page.clone(), cx);
    page.update(cx, |s, cx| {
        s.general.remote_cache_loading = spawned;
        if !spawned {
            s.general.remote_cache_stats = None;
        }
        cx.notify();
    });
}

/// 异步清空全部远程元数据与图标缓存，完成后刷新统计并弹出 Toast 反馈。
pub(in crate::features::settings) fn clear_remote_cache(page: Entity<SettingsPage>, cx: &mut App) {
    if page.read(cx).general.remote_cache_clearing {
        return;
    }
    let Some(cache) = cx.global::<AppState>().remote_cache() else {
        return;
    };

    page.update(cx, |s, cx| {
        s.general.remote_cache_clearing = true;
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || cache.clear_all()).await
    }) else {
        page.update(cx, |s, cx| {
            s.general.remote_cache_clearing = false;
            cx.notify();
        });
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            page.update(cx, |s, cx| {
                s.general.remote_cache_clearing = false;
                cx.notify();
            });
            match outcome {
                Ok(Ok(Ok(()))) => {
                    let community = crate::features::community::CommunityStoreGlobal::entity(cx);
                    community.update(cx, |s, cx| {
                        s.clear_icon_cache(cx);
                        s.clear_memory_caches();
                        cx.notify();
                    });
                    refresh_remote_cache_stats(page.clone(), cx);
                    AppState::push_toast(
                        cx,
                        ToastKind::Success,
                        t!("settings.remote_cache_cleared_toast").to_string(),
                    );
                }
                Ok(Ok(Err(err))) => {
                    AppState::push_toast(
                        cx,
                        ToastKind::Error,
                        t!(
                            "settings.remote_cache_clear_failed_toast",
                            error = err.to_string()
                        )
                        .to_string(),
                    );
                }
                Ok(Err(err)) | Err(err) => {
                    AppState::push_toast(
                        cx,
                        ToastKind::Error,
                        t!(
                            "settings.remote_cache_clear_failed_toast",
                            error = err.to_string()
                        )
                        .to_string(),
                    );
                }
            }
        });
    })
    .detach();
}
