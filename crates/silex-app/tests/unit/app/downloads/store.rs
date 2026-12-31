//! `DownloadStoreState` 白盒单元测试（任务生命周期、60ms 节流合流与筛选状态联动）。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use gpui_kit::{AppContext, AsyncApp, Entity, SharedString, Subscription, TestAppContext};
use silex_core::instance::LoaderKind;
use silex_core::minecraft::InstallEvent;
use silex_core::net::DownloadProgressEvent;

use super::{ContentTaskSpec, DownloadCategory, DownloadStoreState};
use crate::app::downloads::loader::{InstallTaskEvent, LoaderInstallSelection, LoaderListSlot};
use crate::app::downloads::task::{DownloadTaskStage, DownloadTaskStatus};
use crate::infra::runtime::throttle::{
    DEFAULT_MAX_BATCH_SIZE, DEFAULT_THROTTLE_INTERVAL, throttled_channel,
};

/// 订阅下载中心实体通知，返回原子计数句柄与必须保活的订阅守卫。
fn observe_notify_count(
    store: &Entity<DownloadStoreState>,
    cx: &mut TestAppContext,
) -> (Arc<AtomicUsize>, Subscription) {
    let count = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&count);
    let subscription = cx.update(|cx| {
        cx.observe(store, move |_, _| {
            counter.fetch_add(1, Ordering::SeqCst);
        })
    });
    (count, subscription)
}

#[gpui_kit::test]
fn task_registration_cancellation_and_clear_boundaries(cx: &mut TestAppContext) {
    let store = cx.new(|_| DownloadStoreState::new());
    let (notify_count, _sub) = observe_notify_count(&store, cx);

    let (token_combined, token_mod_a, token_mod_b) = store.update(cx, |state, cx| {
        let mut selection = LoaderInstallSelection::default();
        selection.select_loader(LoaderKind::Fabric, "0.16.10".to_owned());
        let t0 = state.register_combined_task("t-combined", "1.21.4", "Fabric Pack", selection, cx);
        let t1 = state.register_content_task(
            ContentTaskSpec {
                id: "t-mod-a".to_owned(),
                label: "Sodium".to_owned(),
                stage: DownloadTaskStage::InstallingContent,
                project_id: Some("proj-a".to_owned()),
                version_id: Some("ver-a1".to_owned()),
                stage_detail: Some("Sodium 0.6".to_owned()),
            },
            cx,
        );
        let t2 = state.register_content_task(
            ContentTaskSpec {
                id: "t-mod-b".to_owned(),
                label: "Lithium".to_owned(),
                stage: DownloadTaskStage::InstallingContent,
                project_id: Some("proj-b".to_owned()),
                version_id: Some("ver-b1".to_owned()),
                stage_detail: None,
            },
            cx,
        );
        (t0, t1, t2)
    });

    // 验证头插顺序与运行态查询
    store.read_with(cx, |state, _| {
        let ids: Vec<&str> = state.tasks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["t-mod-b", "t-mod-a", "t-combined"]);
        assert_eq!(state.running_count(), 3);
        assert_eq!(
            state
                .running_task_for_project("proj-a")
                .map(|t| t.id.as_str()),
            Some("t-mod-a")
        );
        assert_eq!(
            state
                .running_task_for_version("ver-b1")
                .map(|t| t.id.as_str()),
            Some("t-mod-b")
        );
        assert!(state.running_task_for_project("proj-missing").is_none());
    });

    // 取消 t-mod-a：底层 CancellationToken 被取消，且不再被 running_* 匹配
    notify_count.store(0, Ordering::SeqCst);
    store.update(cx, |state, cx| {
        state.cancel_task("t-mod-a", cx);
    });
    assert!(token_mod_a.is_cancelled());
    assert!(!token_combined.is_cancelled());
    assert!(!token_mod_b.is_cancelled());
    assert_eq!(notify_count.load(Ordering::SeqCst), 1);

    store.read_with(cx, |state, _| {
        assert_eq!(state.running_count(), 2);
        assert!(state.running_task_for_project("proj-a").is_none());
        assert!(state.running_task_for_version("ver-a1").is_none());
        let cancelled = state.tasks.iter().find(|t| t.id == "t-mod-a");
        assert!(cancelled.is_some());
        if let Some(task) = cancelled {
            assert_eq!(task.status, DownloadTaskStatus::Cancelled);
            assert_eq!(task.speed_bytes_per_sec, 0);
        }
    });

    // 对已取消任务与未知 ID 再次取消应幂等且不发冗余通知
    store.update(cx, |state, cx| {
        state.cancel_task("t-mod-a", cx);
        state.cancel_task("unknown-task", cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 1);

    // 完成 t-mod-b 后再尝试取消：令牌保持未取消且不发冗余通知
    store.update(cx, |state, cx| {
        state.complete_task("t-mod-b", cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 2);
    store.update(cx, |state, cx| {
        state.cancel_task("t-mod-b", cx);
    });
    assert!(!token_mod_b.is_cancelled());
    assert_eq!(notify_count.load(Ordering::SeqCst), 2);

    // 清理终态任务：仅移除 Cancelled / Completed，保留 Running，且二次清理不发冗余通知
    store.update(cx, |state, cx| {
        state.clear_finished_tasks(cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 3);
    store.read_with(cx, |state, _| {
        assert_eq!(state.tasks.len(), 1);
        assert_eq!(state.tasks[0].id, "t-combined");
        assert_eq!(state.tasks[0].status, DownloadTaskStatus::Running);
    });

    store.update(cx, |state, cx| {
        state.clear_finished_tasks(cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 3);
}

#[gpui_kit::test]
fn apply_task_events_batch_and_throttled_60ms_coalescing(cx: &mut TestAppContext) {
    let store = cx.new(|_| DownloadStoreState::new());
    let (notify_count, _sub) = observe_notify_count(&store, cx);

    let _token = store.update(cx, |state, cx| {
        state.register_combined_task(
            "t-install",
            "1.21.4",
            "1.21.4-fabric",
            LoaderInstallSelection::default(),
            cx,
        )
    });
    notify_count.store(0, Ordering::SeqCst);

    // 空事件切片与未知任务 ID 不触发 cx.notify()
    store.update(cx, |state, cx| {
        state.apply_task_events("t-install", &[], cx);
        state.apply_task_events("missing-task", &[InstallTaskEvent::FilesTotal(2)], cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 0);

    // 单次批量应用多条事件仅触发 1 次通知，且 Vanilla(Completed) 不提前终结联合任务
    let initial_batch = vec![
        InstallTaskEvent::Vanilla(InstallEvent::DownloadingFiles { total_files: 4 }),
        InstallTaskEvent::BytesTotal(4096),
        InstallTaskEvent::DownloadProgress(DownloadProgressEvent::Completed {
            destination: PathBuf::from("client.jar"),
            bytes: 2048,
            source_url: "https://example.invalid/client.jar".to_owned(),
        }),
        InstallTaskEvent::Vanilla(InstallEvent::Completed {
            total_files: 4,
            downloaded_files: 4,
            skipped_files: 0,
        }),
    ];
    store.update(cx, |state, cx| {
        state.apply_task_events("t-install", &initial_batch, cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 1);

    store.read_with(cx, |state, _| {
        let task = &state.tasks[0];
        assert_eq!(task.status, DownloadTaskStatus::Running);
        assert_eq!(task.completed_files, 1);
        assert_eq!(task.downloaded_bytes, 2048);
        assert_eq!(task.total_bytes, 4096);
        assert_eq!(task.stage_detail, None);
    });

    // 通过 throttled_channel + GPUI 虚拟时钟模拟 60ms 消费循环，验证突发进度下通知收敛
    notify_count.store(0, Ordering::SeqCst);
    let (tx, mut rx) = throttled_channel::<InstallTaskEvent>(64);
    let store_for_pump = store.clone();
    let consumer = cx.spawn(move |cx: AsyncApp| async move {
        let executor = cx.background_executor().clone();
        while let Some(batch) = rx
            .recv_batch(&executor, DEFAULT_THROTTLE_INTERVAL, DEFAULT_MAX_BATCH_SIZE)
            .await
        {
            cx.update(|cx| {
                store_for_pump.update(cx, |state, cx| {
                    state.apply_task_events("t-install", &batch, cx);
                });
            });
        }
    });

    // 先让消费协程挂起等待首条事件
    cx.run_until_parked();

    // 突发投递 20 条进度事件
    assert!(tx.try_send(InstallTaskEvent::Stage(
        DownloadTaskStage::InstallingLoader,
        Some("Fabric 0.16.10".to_owned()),
    )));
    for step in 1..=19u64 {
        assert!(tx.try_send(InstallTaskEvent::InFlightBytes(step * 100)));
    }
    cx.run_until_parked();

    // 59ms 尚未到达 60ms 合流时间片终点，不应提前刷 UI
    cx.executor().advance_clock(Duration::from_millis(59));
    cx.run_until_parked();
    assert_eq!(notify_count.load(Ordering::SeqCst), 0);

    // 到达 60ms：20 条突发事件合流为 1 次 cx.notify()
    cx.executor().advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    assert_eq!(notify_count.load(Ordering::SeqCst), 1);

    store.read_with(cx, |state, _| {
        let task = &state.tasks[0];
        assert_eq!(task.stage, DownloadTaskStage::InstallingLoader);
        assert_eq!(task.stage_detail.as_deref(), Some("Fabric 0.16.10"));
        assert_eq!(task.in_flight_bytes, 1900);
        assert_eq!(task.status, DownloadTaskStatus::Running);
    });

    // 发送终结事件并关闭发送端：尾批立即冲刷，不再等待下一个 60ms
    assert!(tx.try_send(InstallTaskEvent::Completed));
    drop(tx);
    cx.run_until_parked();
    assert_eq!(notify_count.load(Ordering::SeqCst), 2);

    store.read_with(cx, |state, _| {
        let task = &state.tasks[0];
        assert_eq!(task.status, DownloadTaskStatus::Completed);
        assert_eq!(task.stage, DownloadTaskStage::Completed);
        assert_eq!(task.in_flight_bytes, 0);
        assert!((task.progress_ratio() - 1.0).abs() < f32::EPSILON);
    });

    drop(consumer);
}

#[gpui_kit::test]
fn category_version_search_and_route_leave_state_transitions(cx: &mut TestAppContext) {
    let store = cx.new(|_| DownloadStoreState::new());
    let (notify_count, _sub) = observe_notify_count(&store, cx);

    // 同分类设置幂等，不发冗余通知
    store.update(cx, |state, cx| {
        state.set_category(DownloadCategory::Minecraft, cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 0);

    // 选中版本并配置 Loader 折叠态与组合选择
    store.update(cx, |state, cx| {
        state.select_version(Some("1.21.4".to_owned()), cx);
        state.expanded_loader = Some(LoaderKind::Forge);
        state
            .loader_selection
            .select_loader(LoaderKind::Forge, "47.3.0".to_owned());
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 1);

    // 重复选中同一版本：保留已展开的 Loader 与选型状态
    store.update(cx, |state, cx| {
        state.select_version(Some("1.21.4".to_owned()), cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 2);
    store.read_with(cx, |state, _| {
        assert_eq!(state.selected_version_id.as_deref(), Some("1.21.4"));
        assert_eq!(state.expanded_loader, Some(LoaderKind::Forge));
        assert_eq!(
            state.loader_selection.summary_label().as_deref(),
            Some("Forge 47.3.0")
        );
    });

    // 切换至不同版本：联动重置 expanded_loader 与 loader_selection
    store.update(cx, |state, cx| {
        state.select_version(Some("1.20.1".to_owned()), cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 3);
    store.read_with(cx, |state, _| {
        assert_eq!(state.selected_version_id.as_deref(), Some("1.20.1"));
        assert_eq!(state.expanded_loader, None);
        assert_eq!(state.loader_selection.summary_label(), None);
    });

    // 切换分类：联动清空 selected_version_id 与 expanded_loader
    store.update(cx, |state, cx| {
        state.expanded_loader = Some(LoaderKind::Fabric);
        state.set_category(DownloadCategory::Mods, cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 4);
    store.read_with(cx, |state, _| {
        assert_eq!(state.category, DownloadCategory::Mods);
        assert_eq!(state.selected_version_id, None);
        assert_eq!(state.expanded_loader, None);
    });

    // 搜索关键词变更触发通知，同值幂等不发冗余通知
    store.update(cx, |state, cx| {
        state.set_search("sodium", cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 5);
    store.update(cx, |state, cx| {
        state.set_search("sodium", cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 5);

    // 离页裁剪仅清空 loader_lists，保留任务队列、搜索词与分类
    let _token = store.update(cx, |state, cx| {
        state
            .loader_lists
            .insert(("1.21.4".to_owned(), "fabric"), LoaderListSlot::Loading);
        state.loader_lists.insert(
            ("1.20.1".to_owned(), "forge"),
            LoaderListSlot::Error(SharedString::from("timeout")),
        );
        let token = state.register_combined_task(
            "t-persist",
            "1.21.4",
            "1.21.4",
            LoaderInstallSelection::default(),
            cx,
        );
        state.trim_on_route_leave();
        token
    });

    store.read_with(cx, |state, _| {
        assert!(state.loader_lists.is_empty());
        assert_eq!(state.category, DownloadCategory::Mods);
        assert_eq!(state.search_query, "sodium");
        assert_eq!(state.tasks.len(), 1);
        assert_eq!(state.tasks[0].id, "t-persist");
    });
}
