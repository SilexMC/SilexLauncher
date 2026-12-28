//! Tokio 运行时桥接与节流聚合通道集成测试。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use silex_app::test_support::infra::{AbortOnDrop, TokioRuntime, throttled_channel};

#[test]
fn tokio_runtime_executes_async_work() -> std::io::Result<()> {
    let rt = TokioRuntime::new()?;
    let value = rt.handle.block_on(async {
        tokio::time::sleep(Duration::from_millis(5)).await;
        42_u32
    });
    assert_eq!(value, 42);
    Ok(())
}

#[test]
fn abort_on_drop_cancels_pending_tokio_task() -> std::io::Result<()> {
    let rt = TokioRuntime::new()?;
    let completed = Arc::new(AtomicBool::new(false));
    let completed_flag = Arc::clone(&completed);

    let guard = AbortOnDrop::new(rt.handle.spawn(async move {
        tokio::time::sleep(Duration::from_secs(30)).await;
        completed_flag.store(true, Ordering::SeqCst);
    }));
    drop(guard);

    rt.handle.block_on(async {
        tokio::time::sleep(Duration::from_millis(20)).await;
    });
    assert!(!completed.load(Ordering::SeqCst));
    Ok(())
}

#[test]
fn throttled_channel_coalesces_burst_and_respects_max_batch() -> std::io::Result<()> {
    let rt = TokioRuntime::new()?;
    rt.handle.block_on(async {
        let (tx, mut rx) = throttled_channel::<u32>(256);
        for i in 0..120_u32 {
            assert!(tx.try_send(i));
        }
        drop(tx);

        let first = rx
            .recv_batch_with_timer(Duration::from_millis(60), 100, tokio::time::sleep)
            .await;
        assert_eq!(first.as_ref().map(Vec::len), Some(100));

        let second = rx
            .recv_batch_with_timer(Duration::from_millis(60), 100, tokio::time::sleep)
            .await;
        assert_eq!(second.as_ref().map(Vec::len), Some(20));

        let end = rx
            .recv_batch_with_timer(Duration::from_millis(10), 100, tokio::time::sleep)
            .await;
        assert!(end.is_none());
    });
    Ok(())
}

#[test]
fn throttled_channel_waits_for_timer_window_without_tokio_reactor() {
    // 模拟 GPUI 前台执行器：当前线程没有任何 Tokio Runtime / Reactor 上下文，
    // 发送端在收到首条事件后保持打开，验证不会触发 `there is no reactor running` panic。
    let (tx, mut rx) = throttled_channel::<u32>(16);
    assert!(tx.try_send(1));
    assert!(tx.try_send(2));

    let fut = rx.recv_batch_with_timer(Duration::from_millis(15), 10, |d| async move {
        std::thread::sleep(d);
    });
    let mut fut = std::pin::pin!(fut);
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);

    assert_eq!(
        fut.as_mut().poll(&mut cx),
        std::task::Poll::Ready(Some(vec![1, 2]))
    );
    drop(tx);
}

#[test]
fn throttled_channel_try_send_does_not_block_when_full() {
    let (tx, mut rx) = throttled_channel::<u32>(2);
    assert!(tx.try_send(1));
    assert!(tx.try_send(2));
    assert!(!tx.try_send(3));

    let drained = rx.try_drain_batch(10);
    assert_eq!(drained, vec![1, 2]);
}
