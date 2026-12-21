//! `silex-app` 桌面应用层集中单元测试。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::config::{DEFAULT_MICROSOFT_CLIENT_ID, resolve_microsoft_client_id};
use crate::i18n::AppLocale;
use crate::runtime::{AbortOnDrop, TokioRuntime};

#[test]
fn default_client_id_is_non_empty() {
    assert!(!DEFAULT_MICROSOFT_CLIENT_ID.is_empty());
    assert!(!resolve_microsoft_client_id().is_empty());
}

#[test]
fn locale_toggle_switches_between_zh_and_en() {
    assert_eq!(AppLocale::ZhCn.code(), "zh-CN");
    assert_eq!(AppLocale::EnUs.code(), "en-US");
    assert_eq!(AppLocale::ZhCn.toggled(), AppLocale::EnUs);
    assert_eq!(AppLocale::EnUs.toggled(), AppLocale::ZhCn);
}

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
