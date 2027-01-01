//! Windows 单实例互斥锁与 `HWND_MESSAGE` 唤醒监听白盒单元测试。

use std::time::{Duration, Instant};

use uuid::Uuid;

use super::{InstanceActivator, SingleInstanceGuard};

#[test]
fn single_instance_guard_acquires_activates_existing_and_releases() {
    let unique = Uuid::new_v4().simple().to_string();
    let mutex_name = format!("Local\\SilexLauncher.TestMutex.{unique}");
    let window_class = format!("SilexLauncherTestActivator_{unique}");

    // 1. 首个实例抢占互斥锁成功，并启动常驻唤醒窗口线程
    let first_guard =
        SingleInstanceGuard::try_acquire_or_activate_named(&mutex_name, &window_class)
            .expect("首次抢占测试互斥锁应成功");

    let (activator, mut rx) =
        InstanceActivator::spawn_with_class(&window_class).expect("启动唤醒监听窗口应成功");

    // 2. 二次抢占返回 None，并向已有监听窗口投递唤醒信号
    let second_guard =
        SingleInstanceGuard::try_acquire_or_activate_named(&mutex_name, &window_class);
    assert!(second_guard.is_none(), "已有实例存活时二次抢占应返回 None");

    let deadline = Instant::now() + Duration::from_secs(2);
    let mut received = false;
    while Instant::now() < deadline {
        if rx.try_recv().is_ok() {
            received = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(received, "二次抢占后已有监听窗口应收到唤醒信号");

    // 3. 再次触发二次抢占，验证常驻监听可反复接收唤醒信号
    let third_guard =
        SingleInstanceGuard::try_acquire_or_activate_named(&mutex_name, &window_class);
    assert!(third_guard.is_none());

    let deadline = Instant::now() + Duration::from_secs(2);
    let mut received_again = false;
    while Instant::now() < deadline {
        if rx.try_recv().is_ok() {
            received_again = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(received_again, "常驻监听窗口应支持连续多次唤醒");

    // 4. 释放监听窗口与首个守卫后，互斥锁应可重新抢占
    drop(activator);
    drop(first_guard);

    let reacquired = SingleInstanceGuard::try_acquire_or_activate_named(&mutex_name, &window_class);
    assert!(reacquired.is_some(), "释放守卫后应可重新抢占互斥锁");
}
