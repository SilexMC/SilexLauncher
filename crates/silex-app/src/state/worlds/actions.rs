//! 单人世界存档异步扫描与 1.20+ QuickPlay 快捷启动动作。

use gpui_kit::{App, AsyncApp};
use silex_core::instance::scan_worlds;

use crate::runtime::TokioRuntime;
use crate::state::launch as launch_actions;
use crate::state::{AppState, NavRoute};

/// 异步扫描指定独立实例 `saves/` 下的世界存档 NBT 摘要。
pub(crate) fn refresh_instance_worlds(cx: &mut App, instance_id: String) {
    let (layout, worlds) = {
        let app = cx.global::<AppState>();
        (app.config.storage_layout(), app.worlds.clone())
    };
    let saves_dir = layout.instance_dir(&instance_id).join("saves");
    worlds.update(cx, |s, cx| {
        s.active_instance_id = Some(instance_id.clone());
        s.loading = true;
        s.last_error = None;
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || scan_worlds(&saves_dir)).await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            worlds.update(cx, |s, cx| {
                s.loading = false;
                match outcome {
                    Ok(Ok(Ok(report))) => {
                        s.worlds = report.worlds;
                        s.skipped_count = report.skipped.len();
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

/// 切换至主页并通过 QuickPlay 快捷启动指定实例的单人世界。
pub(crate) fn quick_play_world(cx: &mut App, instance_id: String, world_folder: String) {
    let versions = cx.global::<AppState>().versions.clone();
    versions.update(cx, |s, cx| {
        s.select_instance(instance_id.clone(), cx);
        s.close_detail(cx);
    });
    AppState::set_route(cx, NavRoute::Home);
    launch_actions::start_launch_world(cx, instance_id, world_folder);
}
