//! `LogStore` 状态变更与 60ms 节流异步泵 `pump_log_batches` 白盒单元测试。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use gpui_kit::{AppContext, AsyncApp, TestAppContext};
use silex_core::launch::{GameLogEvent, GameLogLevel, LogStream};

use super::{LogStore, pump_log_batches};
use crate::infra::runtime::throttle::{
    DEFAULT_MAX_BATCH_SIZE, DEFAULT_THROTTLE_INTERVAL, throttled_channel,
};

fn sample_event(index: usize, level: GameLogLevel) -> GameLogEvent {
    GameLogEvent {
        stream: LogStream::Stdout,
        level,
        message: format!("line-{index}"),
    }
}

#[gpui_kit::test]
fn pump_log_batches_coalesces_burst_within_60ms_into_single_notify(cx: &mut TestAppContext) {
    let store = cx.new(|_| LogStore::new());
    let weak = store.downgrade();

    let notify_count = Arc::new(AtomicUsize::new(0));
    let notify_counter = Arc::clone(&notify_count);
    let _sub = cx.update(|cx| {
        cx.observe(&store, move |_, _| {
            notify_counter.fetch_add(1, Ordering::SeqCst);
        })
    });

    let (tx, rx) = throttled_channel::<GameLogEvent>(256);
    let pump_done = Arc::new(AtomicBool::new(false));
    let pump_done_flag = Arc::clone(&pump_done);
    let _pump_task = cx.spawn(move |mut cx: AsyncApp| async move {
        pump_log_batches(&weak, rx, &mut cx).await;
        pump_done_flag.store(true, Ordering::SeqCst);
    });

    // 突发投递第一批 20 条事件，未推进时钟前仍在 60ms 合流窗口内
    for idx in 0..20 {
        let level = if idx % 2 == 0 {
            GameLogLevel::Info
        } else {
            GameLogLevel::Warn
        };
        assert!(tx.try_send(sample_event(idx, level)));
    }
    cx.run_until_parked();
    assert_eq!(notify_count.load(Ordering::SeqCst), 0);
    cx.read_entity(&store, |store, _| {
        assert!(store.buffer.is_empty());
    });

    // 推进半个时间片（30ms）后再追加 5 条事件，仍应与前 20 条合流且不提前触发通知
    cx.executor().advance_clock(DEFAULT_THROTTLE_INTERVAL / 2);
    cx.run_until_parked();
    for idx in 20..25 {
        assert!(tx.try_send(sample_event(idx, GameLogLevel::Info)));
    }
    cx.run_until_parked();
    assert_eq!(notify_count.load(Ordering::SeqCst), 0);

    // 跨过 60ms 节流时间片，所有 25 条日志应合流为单次 cx.notify()
    cx.executor().advance_clock(DEFAULT_THROTTLE_INTERVAL);
    cx.run_until_parked();

    assert_eq!(notify_count.load(Ordering::SeqCst), 1);
    cx.read_entity(&store, |store, _| {
        assert_eq!(store.buffer.len(), 25);
        assert_eq!(
            store.buffer.entries.front().map(|e| e.message.as_str()),
            Some("line-0")
        );
        assert_eq!(
            store.buffer.entries.back().map(|e| e.message.as_str()),
            Some("line-24")
        );
    });

    // 关闭发送端后异步泵应平滑退出且不产生多余空通知
    drop(tx);
    cx.run_until_parked();
    assert!(pump_done.load(Ordering::SeqCst));
    assert_eq!(notify_count.load(Ordering::SeqCst), 1);
}

#[gpui_kit::test]
fn pump_log_batches_splits_over_max_batch_and_drains_tail_on_close(cx: &mut TestAppContext) {
    let store = cx.new(|_| LogStore::new());
    let weak = store.downgrade();

    let notify_count = Arc::new(AtomicUsize::new(0));
    let notify_counter = Arc::clone(&notify_count);
    let _sub = cx.update(|cx| {
        cx.observe(&store, move |_, _| {
            notify_counter.fetch_add(1, Ordering::SeqCst);
        })
    });

    let tail_count = 37;
    let total_count = DEFAULT_MAX_BATCH_SIZE + tail_count;
    let (tx, rx) = throttled_channel::<GameLogEvent>(total_count + 64);
    let pump_done = Arc::new(AtomicBool::new(false));
    let pump_done_flag = Arc::clone(&pump_done);
    let _pump_task = cx.spawn(move |mut cx: AsyncApp| async move {
        pump_log_batches(&weak, rx, &mut cx).await;
        pump_done_flag.store(true, Ordering::SeqCst);
    });

    for idx in 0..total_count {
        assert!(tx.try_send(sample_event(idx, GameLogLevel::Info)));
    }

    // 达到 512 条上限的首批应无需等待 60ms 立即切分并通知一次；尾批仍在等待窗口或关闭
    cx.run_until_parked();
    assert_eq!(notify_count.load(Ordering::SeqCst), 1);
    cx.read_entity(&store, |store, _| {
        assert_eq!(store.buffer.len(), DEFAULT_MAX_BATCH_SIZE);
        assert_eq!(
            store.buffer.entries.back().map(|e| e.message.as_str()),
            Some("line-511")
        );
    });

    // 关闭发送端后，即使不推进时钟也必须立即排空全部尾批且不丢最后一帧
    drop(tx);
    cx.run_until_parked();

    assert!(pump_done.load(Ordering::SeqCst));
    assert_eq!(notify_count.load(Ordering::SeqCst), 2);
    cx.read_entity(&store, |store, _| {
        assert_eq!(store.buffer.len(), total_count);
        assert_eq!(
            store.buffer.entries.front().map(|e| e.message.as_str()),
            Some("line-0")
        );
        let expected_last = format!("line-{}", total_count - 1);
        assert_eq!(
            store.buffer.entries.back().map(|e| e.message.as_str()),
            Some(expected_last.as_str())
        );
    });
}

#[gpui_kit::test]
fn pump_log_batches_exits_gracefully_when_log_store_is_dropped(cx: &mut TestAppContext) {
    let store = cx.new(|_| LogStore::new());
    let weak = store.downgrade();

    let (tx, rx) = throttled_channel::<GameLogEvent>(64);
    let pump_done = Arc::new(AtomicBool::new(false));
    let pump_done_flag = Arc::clone(&pump_done);
    let _pump_task = cx.spawn(move |mut cx: AsyncApp| async move {
        pump_log_batches(&weak, rx, &mut cx).await;
        pump_done_flag.store(true, Ordering::SeqCst);
    });

    // 先确认泵在实体存活期间正常工作
    assert!(tx.try_send(sample_event(0, GameLogLevel::Info)));
    assert!(tx.try_send(sample_event(1, GameLogLevel::Info)));
    cx.run_until_parked();
    cx.executor().advance_clock(DEFAULT_THROTTLE_INTERVAL);
    cx.run_until_parked();
    cx.read_entity(&store, |store, _| {
        assert_eq!(store.buffer.len(), 2);
    });
    assert!(!pump_done.load(Ordering::SeqCst));

    // 释放唯一强引用 Entity<LogStore>，使 WeakEntity 升级失败
    drop(store);
    cx.run_until_parked();

    // 继续投递事件并推进时钟，泵检测到实体已释放后应优雅退出且不 panic、不挂起
    assert!(tx.try_send(sample_event(2, GameLogLevel::Warn)));
    assert!(tx.try_send(sample_event(3, GameLogLevel::Error)));
    cx.run_until_parked();
    cx.executor().advance_clock(DEFAULT_THROTTLE_INTERVAL);
    cx.run_until_parked();

    assert!(pump_done.load(Ordering::SeqCst));
    assert!(tx.is_closed());
    assert!(!tx.try_send(sample_event(4, GameLogLevel::Info)));
}

#[gpui_kit::test]
fn log_store_mutations_and_notify_idempotency(cx: &mut TestAppContext) {
    let store = cx.new(|_| LogStore::new());

    let notify_count = Arc::new(AtomicUsize::new(0));
    let notify_counter = Arc::clone(&notify_count);
    let _sub = cx.update(|cx| {
        cx.observe(&store, move |_, _| {
            notify_counter.fetch_add(1, Ordering::SeqCst);
        })
    });

    // 空批次追加不应触发冗余通知
    cx.update_entity(&store, |store, cx| {
        store.append_batch(Vec::new(), cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 0);
    cx.read_entity(&store, |store, _| {
        assert!(store.buffer.is_empty());
    });

    // 非空批次追加精准触发 1 次通知
    cx.update_entity(&store, |store, cx| {
        store.append_batch(vec![sample_event(0, GameLogLevel::Info)], cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 1);

    // 级别过滤与当前值一致时不触发通知，变化时精准触发
    cx.update_entity(&store, |store, cx| {
        store.set_level_filter(None, cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 1);

    cx.update_entity(&store, |store, cx| {
        store.set_level_filter(Some(GameLogLevel::Error), cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 2);

    cx.update_entity(&store, |store, cx| {
        store.set_level_filter(Some(GameLogLevel::Error), cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 2);

    // 关键词过滤与当前值一致时不触发通知，变化时精准触发
    cx.update_entity(&store, |store, cx| {
        store.set_keyword("", cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 2);

    cx.update_entity(&store, |store, cx| {
        store.set_keyword("NullPointer", cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 3);

    cx.update_entity(&store, |store, cx| {
        store.set_keyword("NullPointer", cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 3);

    // 标记进程退出应清空运行态、写入退出码并触发通知
    cx.update_entity(&store, |store, cx| {
        store.running_pid = Some(4242);
        store.mark_process_exited(Some(1), cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), 4);
    cx.read_entity(&store, |store, _| {
        assert_eq!(store.running_pid, None);
        assert_eq!(store.last_exit_code, Some(1));
        assert!(!store.is_process_running());
        assert_eq!(store.filter.level, Some(GameLogLevel::Error));
        assert_eq!(store.filter.keyword, "NullPointer");
    });
}
