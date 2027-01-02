//! `InstanceStoreState` 启动准备取消收敛、选中回退、详情导航与筛选排序白盒单元测试。

use std::future::pending;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use gpui_kit::{AppContext, Context, Task, TestAppContext};
use silex_core::instance::{InstanceConfig, InstanceManifest, InstanceRecord, LoaderSpec};
use tokio_util::sync::CancellationToken;

use super::{InstanceDetailTab, InstanceSort, InstanceStoreState, LaunchPhase};

/// 在被丢弃时将原子哨兵置为 `true`，用于验证启动准备任务被立即 Drop 取消。
struct DropSentinel(Arc<AtomicBool>);

impl Drop for DropSentinel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// 构造测试用独立实例记录。
fn sample_instance(id: &str, name: &str, mc_version: &str) -> InstanceRecord {
    InstanceRecord {
        manifest: InstanceManifest {
            id: id.to_owned(),
            name: name.to_owned(),
            mc_version: mc_version.to_owned(),
            loader: LoaderSpec::vanilla(),
            icon_path: None,
            created_at: 1_700_000_000,
            last_played_at: None,
            play_time_secs: 0,
            overrides: InstanceConfig::default(),
        },
        instance_dir: PathBuf::from(format!("instances/{id}")),
    }
}

/// 生成一个挂起且持有 Drop 哨兵的启动准备任务。
fn spawn_pending_launch_task(cx: &mut Context<InstanceStoreState>) -> (Task<()>, Arc<AtomicBool>) {
    let dropped = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&dropped);
    let task = cx.spawn(async move |_, _| {
        let _sentinel = DropSentinel(flag);
        pending::<()>().await;
    });
    (task, dropped)
}

#[gpui_kit::test]
fn cancel_launch_preparation_cancels_token_drops_task_and_is_idempotent(cx: &mut TestAppContext) {
    let store = cx.new(|_| InstanceStoreState::new());
    let notify_count = Arc::new(AtomicUsize::new(0));
    let notify_counter = Arc::clone(&notify_count);
    let _sub = cx.update(|cx| {
        cx.observe(&store, move |_, _| {
            notify_counter.fetch_add(1, Ordering::SeqCst);
        })
    });

    let token = CancellationToken::new();
    let token_for_store = token.clone();
    let dropped = store.update(cx, |state, cx| {
        state.set_launch_phase(LaunchPhase::Java, 0.45, cx);
        let (task, dropped) = spawn_pending_launch_task(cx);
        state.bind_launch_task(token_for_store, task, cx);
        dropped
    });
    cx.run_until_parked();

    assert!(!token.is_cancelled());
    assert!(!dropped.load(Ordering::SeqCst));
    let before_cancel = notify_count.load(Ordering::SeqCst);
    assert!(before_cancel >= 1);
    store.read_with(cx, |state, _| {
        assert_eq!(state.launch_phase, LaunchPhase::Java);
        assert_eq!(state.launch_progress, 0.45);
        assert!(state.launch_cancel.is_some());
    });

    // 首次取消：令牌置取消、旧任务推进执行器后 Drop、阶段归 Idle、进度归 0.0 并触发通知
    store.update(cx, |state, cx| {
        state.cancel_launch_preparation(cx);
    });
    cx.run_until_parked();

    assert!(token.is_cancelled());
    assert!(dropped.load(Ordering::SeqCst));
    let after_first_cancel = notify_count.load(Ordering::SeqCst);
    assert!(after_first_cancel > before_cancel);
    store.read_with(cx, |state, _| {
        assert_eq!(state.launch_phase, LaunchPhase::Idle);
        assert_eq!(state.launch_progress, 0.0);
        assert!(state.launch_cancel.is_none());
    });

    // 再次取消应保持幂等状态，不破坏已收敛的空闲态
    store.update(cx, |state, cx| {
        state.cancel_launch_preparation(cx);
    });

    assert!(token.is_cancelled());
    assert!(dropped.load(Ordering::SeqCst));
    store.read_with(cx, |state, _| {
        assert_eq!(state.launch_phase, LaunchPhase::Idle);
        assert_eq!(state.launch_progress, 0.0);
        assert!(state.launch_cancel.is_none());
    });
}

#[gpui_kit::test]
fn active_fallback_detail_navigation_filtering_and_idempotent_notifications(
    cx: &mut TestAppContext,
) {
    let store = cx.new(|_| InstanceStoreState::new());
    let notify_count = Arc::new(AtomicUsize::new(0));
    let notify_counter = Arc::clone(&notify_count);
    let _sub = cx.update(|cx| {
        cx.observe(&store, move |_, _| {
            notify_counter.fetch_add(1, Ordering::SeqCst);
        })
    });

    store.update(cx, |state, _| {
        state.instances = vec![
            sample_instance("zebra-1-20", "Zebra Pack", "1.20.4"),
            sample_instance("alpha-1-21", "Alpha Vanilla", "1.21.4"),
            sample_instance("mid-fabric", "Mid Fabric", "1.21.1"),
        ];
    });

    // 未显式选中或选中已失效 ID 时，active_instance 安全回落至首项
    store.read_with(cx, |state, _| {
        assert_eq!(
            state
                .active_instance()
                .map(|inst| inst.manifest.id.as_str()),
            Some("zebra-1-20")
        );
    });

    store.update(cx, |state, cx| {
        state.select_instance("mid-fabric", cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 1);
    store.read_with(cx, |state, _| {
        assert_eq!(
            state
                .active_instance()
                .map(|inst| inst.manifest.id.as_str()),
            Some("mid-fabric")
        );
    });

    store.update(cx, |state, cx| {
        state.select_instance("removed-instance", cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 2);
    store.read_with(cx, |state, _| {
        assert_eq!(
            state
                .active_instance()
                .map(|inst| inst.manifest.id.as_str()),
            Some("zebra-1-20")
        );
    });

    // 详情页打开、Tab 切换、关闭及幂等去重通知校验
    store.update(cx, |state, cx| {
        state.open_detail("alpha-1-21", cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 3);
    store.read_with(cx, |state, _| {
        assert_eq!(
            state
                .editing_instance()
                .map(|inst| inst.manifest.id.as_str()),
            Some("alpha-1-21")
        );
        assert_eq!(state.detail_tab, InstanceDetailTab::Content);
    });

    // 切换到当前已激活的 Tab 不应触发冗余 notify
    store.update(cx, |state, cx| {
        state.set_detail_tab(InstanceDetailTab::Content, cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 3);

    store.update(cx, |state, cx| {
        state.set_detail_tab(InstanceDetailTab::Settings, cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 4);
    store.read_with(cx, |state, _| {
        assert_eq!(state.detail_tab, InstanceDetailTab::Settings);
    });

    // 再次设置相同 Tab 不应触发冗余 notify
    store.update(cx, |state, cx| {
        state.set_detail_tab(InstanceDetailTab::Settings, cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 4);

    store.update(cx, |state, cx| {
        state.close_detail(cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 5);
    store.read_with(cx, |state, _| {
        assert!(state.editing_instance_id.is_none());
        assert!(state.editing_instance().is_none());
    });

    // 已关闭详情页时重复 close_detail 不应触发冗余 notify
    store.update(cx, |state, cx| {
        state.close_detail(cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 5);

    // 筛选与排序验证：默认 LastPlayed 保留原序，toggle_sort 切至 Name 按名称升序
    store.read_with(cx, |state, _| {
        let ids: Vec<&str> = state
            .filtered_instances()
            .into_iter()
            .map(|inst| inst.manifest.id.as_str())
            .collect();
        assert_eq!(ids, vec!["zebra-1-20", "alpha-1-21", "mid-fabric"]);
    });

    store.update(cx, |state, cx| {
        state.toggle_sort(cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 6);
    store.read_with(cx, |state, _| {
        assert_eq!(state.sort, InstanceSort::Name);
        let ids: Vec<&str> = state
            .filtered_instances()
            .into_iter()
            .map(|inst| inst.manifest.id.as_str())
            .collect();
        assert_eq!(ids, vec!["alpha-1-21", "mid-fabric", "zebra-1-20"]);
    });

    // 按 MC 版本号筛选并校验同词 set_search 幂等
    store.update(cx, |state, cx| {
        state.set_search("1.21", cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 7);
    store.read_with(cx, |state, _| {
        let ids: Vec<&str> = state
            .filtered_instances()
            .into_iter()
            .map(|inst| inst.manifest.id.as_str())
            .collect();
        assert_eq!(ids, vec!["alpha-1-21", "mid-fabric"]);
    });

    store.update(cx, |state, cx| {
        state.set_search("1.21", cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 7);

    // 忽略大小写按名称筛选
    store.update(cx, |state, cx| {
        state.set_search("ZEBRA", cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 8);
    store.read_with(cx, |state, _| {
        let ids: Vec<&str> = state
            .filtered_instances()
            .into_iter()
            .map(|inst| inst.manifest.id.as_str())
            .collect();
        assert_eq!(ids, vec!["zebra-1-20"]);
    });
}

#[gpui_kit::test]
fn duplicating_instance_id_tracks_in_flight_duplication_state(cx: &mut TestAppContext) {
    let store = cx.new(|_| InstanceStoreState::new());

    store.read_with(cx, |state, _| {
        assert!(!state.is_duplicating());
        assert!(!state.is_deleting());
        assert!(!state.is_mutating_instance());
        assert!(state.duplicating_instance_id.is_none());
    });

    store.update(cx, |state, cx| {
        state.duplicating_instance_id = Some("alpha-1-21".to_owned());
        cx.notify();
    });
    store.read_with(cx, |state, _| {
        assert!(state.is_duplicating());
        assert!(!state.is_deleting());
        assert!(state.is_mutating_instance());
        assert_eq!(state.duplicating_instance_id.as_deref(), Some("alpha-1-21"));
    });

    store.update(cx, |state, cx| {
        state.duplicating_instance_id = None;
        cx.notify();
    });
    store.read_with(cx, |state, _| {
        assert!(!state.is_duplicating());
        assert!(!state.is_deleting());
        assert!(!state.is_mutating_instance());
        assert!(state.duplicating_instance_id.is_none());
    });
}

#[gpui_kit::test]
fn deleting_instance_id_tracks_in_flight_deletion_and_mutation_mutex(cx: &mut TestAppContext) {
    let store = cx.new(|_| InstanceStoreState::new());

    store.read_with(cx, |state, _| {
        assert!(!state.is_deleting());
        assert!(!state.is_duplicating());
        assert!(!state.is_mutating_instance());
        assert!(state.deleting_instance_id.is_none());
    });

    store.update(cx, |state, cx| {
        state.deleting_instance_id = Some("alpha-1-21".to_owned());
        cx.notify();
    });
    store.read_with(cx, |state, _| {
        assert!(state.is_deleting());
        assert!(!state.is_duplicating());
        assert!(state.is_mutating_instance());
        assert_eq!(state.deleting_instance_id.as_deref(), Some("alpha-1-21"));
    });

    store.update(cx, |state, cx| {
        state.deleting_instance_id = None;
        cx.notify();
    });
    store.read_with(cx, |state, _| {
        assert!(!state.is_deleting());
        assert!(!state.is_duplicating());
        assert!(!state.is_mutating_instance());
        assert!(state.deleting_instance_id.is_none());
    });
}
