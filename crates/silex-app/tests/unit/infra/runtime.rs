//! `TokioRuntime` 白盒单元测试（验证 `spawn_detached` 不受 `AbortOnDrop` 误杀）。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui_kit::TestAppContext;

use super::TokioRuntime;

#[gpui_kit::test]
fn spawn_detached_runs_to_completion_across_await(cx: &mut TestAppContext) {
    let completed = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&completed);
    let notify = Arc::new(tokio::sync::Notify::new());
    let notify_done = Arc::clone(&notify);

    let handle = cx.update(|cx| {
        assert!(TokioRuntime::init(cx).is_ok());
        TokioRuntime::spawn_detached(cx, async move {
            tokio::time::sleep(Duration::from_millis(15)).await;
            flag.store(true, Ordering::SeqCst);
            notify_done.notify_one();
        });
        TokioRuntime::handle(cx)
    });

    let Some(handle) = handle else {
        panic!("TokioRuntime should be initialized");
    };

    let waited = handle.block_on(async {
        tokio::time::timeout(Duration::from_secs(2), notify.notified())
            .await
            .is_ok()
    });
    assert!(waited, "spawn_detached 任务应在超时前完成而非被立即取消");
    assert!(completed.load(Ordering::SeqCst));
}
