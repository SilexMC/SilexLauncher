//! `AppState` 全局状态中枢白盒单元测试（Toast 虚拟时钟自动过期与路由切换生命周期钩子）。

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::{App, Global, TestAppContext};
use silex_core::config::AppConfig;

use super::AppState;
use crate::app::downloads::DownloadStoreGlobal;
use crate::app::downloads::loader::{LoaderInstallSelection, LoaderListSlot};
use crate::app::navigation::{NavRoute, RouteTransitionHooks, SettingsSection};
use crate::app::toast::ToastKind;
use crate::infra::i18n::AppLocale;

/// 测试专用全局路由钩子调用记录器（每个 `TestAppContext` 独立隔离）。
struct RouteHookRecorder {
    events: Vec<(&'static str, NavRoute)>,
}

impl Global for RouteHookRecorder {}

fn record_route_leave(cx: &mut App, route: NavRoute) {
    cx.global_mut::<RouteHookRecorder>()
        .events
        .push(("leave", route));
    if route == NavRoute::Downloads {
        let store = DownloadStoreGlobal::entity(cx);
        store.update(cx, |state, _| state.trim_on_route_leave());
    }
}

fn record_route_enter(cx: &mut App, route: NavRoute) {
    cx.global_mut::<RouteHookRecorder>()
        .events
        .push(("enter", route));
}

fn init_test_app_state(cx: &mut App) {
    let config = AppConfig::with_default_minecraft_dir(PathBuf::from(".minecraft"));
    let cache = AppState::init_with_config(cx, AppLocale::ZhCn, config, None);
    assert!(cache.is_none());
}

#[gpui_kit::test]
fn toast_virtual_clock_expiration_and_manual_dismiss(cx: &mut TestAppContext) {
    let (info_id, error_id, success_id) = cx.update(|cx| {
        init_test_app_state(cx);
        let info = AppState::push_toast(cx, ToastKind::Info, "普通提示");
        let error = AppState::push_toast(cx, ToastKind::Error, "错误提示");
        let success = AppState::push_toast(cx, ToastKind::Success, "成功提示");
        (info, error, success)
    });

    assert_eq!(info_id, 1);
    assert_eq!(error_id, 2);
    assert_eq!(success_id, 3);

    // 先驱动前台任务注册虚拟时钟计时器，确保计时起点准确对齐 t = 0
    cx.run_until_parked();

    // 提前手动关闭第三条，并验证重复关闭与未知 ID 幂等
    cx.update(|cx| {
        AppState::dismiss_toast(cx, success_id);
        AppState::dismiss_toast(cx, success_id);
        AppState::dismiss_toast(cx, 9999);
    });

    let remaining_ids: Vec<u64> = cx.read(|cx| {
        cx.global::<AppState>()
            .toasts
            .iter()
            .map(|item| item.id)
            .collect()
    });
    assert_eq!(remaining_ids, vec![info_id, error_id]);

    // 推进至 3499ms：Info（3500ms）与 Error（5000ms）均未到期
    cx.executor().advance_clock(Duration::from_millis(3499));
    cx.run_until_parked();
    let remaining_before_info_ttl = cx.read(|cx| cx.global::<AppState>().toasts.len());
    assert_eq!(remaining_before_info_ttl, 2);

    // 再推进 1ms（累计 3500ms）：Info 自动消失，Error 仍在队列中
    cx.executor().advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    let remaining_after_info_ttl: Vec<u64> = cx.read(|cx| {
        cx.global::<AppState>()
            .toasts
            .iter()
            .map(|item| item.id)
            .collect()
    });
    assert_eq!(remaining_after_info_ttl, vec![error_id]);

    // 推进至 4999ms：Error 尚未到期
    cx.executor().advance_clock(Duration::from_millis(1499));
    cx.run_until_parked();
    let remaining_before_error_ttl = cx.read(|cx| cx.global::<AppState>().toasts.len());
    assert_eq!(remaining_before_error_ttl, 1);

    // 再推进 1ms（累计 5000ms）：Error 自动消失，队列清空
    cx.executor().advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    let remaining_after_error_ttl = cx.read(|cx| cx.global::<AppState>().toasts.len());
    assert_eq!(remaining_after_error_ttl, 0);
}

#[gpui_kit::test]
fn route_transition_hooks_java_guide_and_downloads_trim(cx: &mut TestAppContext) {
    cx.update(|cx| {
        init_test_app_state(cx);
        DownloadStoreGlobal::init(cx);
        cx.set_global(RouteHookRecorder { events: Vec::new() });
        AppState::set_route_hooks(
            cx,
            RouteTransitionHooks {
                on_leave: record_route_leave,
                on_enter: record_route_enter,
            },
        );
    });

    // 同路由切换不触发任何生命周期钩子
    cx.update(|cx| {
        AppState::set_route(cx, NavRoute::Home);
    });
    cx.read(|cx| {
        assert_eq!(cx.global::<AppState>().route, NavRoute::Home);
        assert!(cx.global::<RouteHookRecorder>().events.is_empty());
    });

    // 切换至下载中心：按 on_leave -> on_enter 顺序触发
    cx.update(|cx| {
        AppState::set_route(cx, NavRoute::Downloads);
    });
    cx.read(|cx| {
        assert_eq!(cx.global::<AppState>().route, NavRoute::Downloads);
        assert_eq!(
            cx.global::<RouteHookRecorder>().events,
            vec![("leave", NavRoute::Home), ("enter", NavRoute::Downloads)]
        );
    });

    // 在下载页写入可裁剪的 Loader 缓存与需要保留的进行中任务
    cx.update(|cx| {
        let store = DownloadStoreGlobal::entity(cx);
        store.update(cx, |state, cx| {
            state
                .loader_lists
                .insert(("1.21.4".to_owned(), "fabric"), LoaderListSlot::Loading);
            let _token = state.register_combined_task(
                "task-keep",
                "1.21.4",
                "1.21.4",
                LoaderInstallSelection::default(),
                cx,
            );
        });
    });

    // 触发缺失 Java 21 引导：离开 Downloads 裁剪 loader_lists 但保留 tasks，并写入待消费意图
    cx.update(|cx| {
        AppState::open_java_download_guide(cx, 21);
    });
    cx.read(|cx| {
        let state = cx.global::<AppState>();
        assert_eq!(state.route, NavRoute::Settings);
        assert_eq!(state.pending_settings_section, Some(SettingsSection::Java));
        assert_eq!(state.pending_java_download_major, Some(21));

        assert_eq!(
            cx.global::<RouteHookRecorder>().events,
            vec![
                ("leave", NavRoute::Home),
                ("enter", NavRoute::Downloads),
                ("leave", NavRoute::Downloads),
                ("enter", NavRoute::Settings),
            ]
        );

        let store = DownloadStoreGlobal::entity(cx);
        let dl = store.read(cx);
        assert!(dl.loader_lists.is_empty());
        assert_eq!(dl.tasks.len(), 1);
        assert_eq!(dl.tasks[0].id, "task-keep");
    });

    // 已在 Settings 路由下直达另一子分区：不重复触发路由钩子，但更新待消费分区
    cx.update(|cx| {
        AppState::open_settings_section(cx, SettingsSection::Theme);
    });
    cx.read(|cx| {
        let state = cx.global::<AppState>();
        assert_eq!(state.route, NavRoute::Settings);
        assert_eq!(state.pending_settings_section, Some(SettingsSection::Theme));
        assert_eq!(cx.global::<RouteHookRecorder>().events.len(), 4);
    });
}
