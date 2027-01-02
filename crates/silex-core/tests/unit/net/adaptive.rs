//! `net::adaptive` 弱网自适应并发控制器白盒单元测试（随 `net::adaptive` 通过 `#[path]` 挂载）。

use std::time::Duration;

use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::AdaptiveConcurrency;
use crate::error::{CoreError, Result};

#[test]
fn new_clamps_bounds_and_uses_defaults() {
    let zero = AdaptiveConcurrency::new(0);
    assert_eq!(zero.current_limit(), 1);
    assert_eq!(zero.in_flight(), 0);
    zero.record_congestion();
    assert_eq!(zero.current_limit(), 1);

    let one = AdaptiveConcurrency::new(1);
    assert_eq!(one.current_limit(), 1);
    one.record_congestion();
    assert_eq!(one.current_limit(), 1);

    let normal = AdaptiveConcurrency::new(8);
    assert_eq!(normal.current_limit(), 8);
    assert_eq!(normal.in_flight(), 0);
}

#[tokio::test]
async fn congestion_shrinks_multiplicatively_with_cooldown_debounce() {
    let controller = AdaptiveConcurrency::with_settings(2, 8, Duration::from_millis(50), 4);
    assert_eq!(controller.current_limit(), 8);

    // 首次拥塞：8 -> 4
    controller.record_congestion();
    assert_eq!(controller.current_limit(), 4);

    // 冷却期内连续触发拥塞应防抖，不重复腰斩
    controller.record_congestion();
    controller.record_congestion();
    assert_eq!(controller.current_limit(), 4);

    // 冷却期过后再次拥塞：4 -> 2
    tokio::time::sleep(Duration::from_millis(65)).await;
    controller.record_congestion();
    assert_eq!(controller.current_limit(), 2);

    // 再次冷却过后拥塞仍不得低于 min_concurrency（2）
    tokio::time::sleep(Duration::from_millis(65)).await;
    controller.record_congestion();
    assert_eq!(controller.current_limit(), 2);
}

#[test]
fn success_grows_additively_and_congestion_resets_streak() {
    // 冷却期设长一些，以便在冷却期内验证拥塞会清空连续成功计数而不再次减半
    let controller = AdaptiveConcurrency::with_settings(2, 6, Duration::from_secs(60), 3);
    assert_eq!(controller.current_limit(), 6);

    // 首次拥塞：6 -> 3
    controller.record_congestion();
    assert_eq!(controller.current_limit(), 3);

    // 连续成功 2 次尚未达到阈值 3
    controller.record_success();
    controller.record_success();
    assert_eq!(controller.current_limit(), 3);

    // 穿插一次拥塞（处于冷却期内，不降限但必须重置连续成功计数）
    controller.record_congestion();
    assert_eq!(controller.current_limit(), 3);

    // 重置后再次连续成功 2 次仍不应扩容，第 3 次才加性增至 4
    controller.record_success();
    controller.record_success();
    assert_eq!(controller.current_limit(), 3);
    controller.record_success();
    assert_eq!(controller.current_limit(), 4);

    // 继续每次连续成功 3 次递增 1，直至 max_concurrency（6）
    for expected in [5, 6] {
        controller.record_success();
        controller.record_success();
        assert_eq!(controller.current_limit(), expected - 1);
        controller.record_success();
        assert_eq!(controller.current_limit(), expected);
    }

    // 达到上限后继续成功不应超过 max_concurrency
    for _ in 0..6 {
        controller.record_success();
    }
    assert_eq!(controller.current_limit(), 6);
}

#[tokio::test]
async fn acquire_blocks_at_limit_until_permit_dropped() -> Result<()> {
    let controller = AdaptiveConcurrency::with_settings(1, 2, Duration::from_secs(1), 4);
    let cancel = CancellationToken::new();

    let permit1 = controller.acquire(&cancel).await?;
    let permit2 = controller.acquire(&cancel).await?;
    assert_eq!(controller.in_flight(), 2);

    let (acquired_tx, mut acquired_rx) = oneshot::channel();
    let waiter_controller = controller.clone();
    let waiter_cancel = cancel.clone();
    let waiter = tokio::spawn(async move {
        let permit = waiter_controller.acquire(&waiter_cancel).await?;
        let _send_result = acquired_tx.send(());
        Ok::<_, CoreError>(permit)
    });

    // 在旧许可释放前，等待者应保持阻塞
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert!(acquired_rx.try_recv().is_err());
    assert_eq!(controller.in_flight(), 2);

    // 释放一个旧许可后，等待者应立即获准放行
    drop(permit1);
    let recv_result = tokio::time::timeout(Duration::from_secs(1), &mut acquired_rx).await;
    assert!(recv_result.is_ok(), "释放旧许可后等待者应在超时前获得许可");
    assert_eq!(controller.in_flight(), 2);

    let permit3 = match waiter.await {
        Ok(res) => res?,
        Err(err) => {
            return Err(CoreError::InvalidConfig {
                detail: format!("waiter task failed to join: {err}"),
            });
        }
    };

    drop(permit2);
    drop(permit3);
    assert_eq!(controller.in_flight(), 0);
    Ok(())
}

#[tokio::test]
async fn acquire_wakes_waiter_when_limit_grows() -> Result<()> {
    let controller = AdaptiveConcurrency::with_settings(1, 2, Duration::from_secs(1), 2);
    let cancel = CancellationToken::new();

    // 先将上限从 2 降至 1 并占满唯一槽位
    controller.record_congestion();
    assert_eq!(controller.current_limit(), 1);
    let permit1 = controller.acquire(&cancel).await?;
    assert_eq!(controller.in_flight(), 1);

    let (acquired_tx, mut acquired_rx) = oneshot::channel();
    let waiter_controller = controller.clone();
    let waiter_cancel = cancel.clone();
    let waiter = tokio::spawn(async move {
        let permit = waiter_controller.acquire(&waiter_cancel).await?;
        let _send_result = acquired_tx.send(());
        Ok::<_, CoreError>(permit)
    });

    tokio::time::sleep(Duration::from_millis(30)).await;
    assert!(acquired_rx.try_recv().is_err());

    // 连续成功 2 次触发扩容（1 -> 2），应自动唤醒等待者
    controller.record_success();
    controller.record_success();
    assert_eq!(controller.current_limit(), 2);

    let recv_result = tokio::time::timeout(Duration::from_secs(1), &mut acquired_rx).await;
    assert!(recv_result.is_ok(), "扩容后等待者应在超时前获得许可");
    assert_eq!(controller.in_flight(), 2);

    let permit2 = match waiter.await {
        Ok(res) => res?,
        Err(err) => {
            return Err(CoreError::InvalidConfig {
                detail: format!("waiter task failed to join: {err}"),
            });
        }
    };

    drop(permit1);
    drop(permit2);
    assert_eq!(controller.in_flight(), 0);
    Ok(())
}

#[tokio::test]
async fn acquire_respects_cancellation_without_leaking_in_flight() -> Result<()> {
    let controller = AdaptiveConcurrency::with_settings(1, 1, Duration::from_secs(1), 4);

    // 已取消令牌应立即返回 Cancelled 且不占用在途计数
    let pre_cancelled = CancellationToken::new();
    pre_cancelled.cancel();
    let pre_result = controller.acquire(&pre_cancelled).await;
    assert!(matches!(pre_result, Err(CoreError::Cancelled)));
    assert_eq!(controller.in_flight(), 0);

    // 占满并发槽位后，在等待期间触发取消
    let active_cancel = CancellationToken::new();
    let permit = controller.acquire(&active_cancel).await?;
    assert_eq!(controller.in_flight(), 1);

    let waiter_controller = controller.clone();
    let waiter_cancel = CancellationToken::new();
    let cancel_trigger = waiter_cancel.clone();
    let waiter = tokio::spawn(async move { waiter_controller.acquire(&waiter_cancel).await });

    tokio::time::sleep(Duration::from_millis(30)).await;
    cancel_trigger.cancel();

    let waiter_outcome = tokio::time::timeout(Duration::from_secs(1), waiter).await;
    match waiter_outcome {
        Ok(Ok(Err(CoreError::Cancelled))) => {}
        other => {
            return Err(CoreError::InvalidConfig {
                detail: format!("expected Cancelled outcome, got {other:?}"),
            });
        }
    }

    // 取消后在途计数不得泄漏
    assert_eq!(controller.in_flight(), 1);
    drop(permit);
    assert_eq!(controller.in_flight(), 0);
    Ok(())
}
