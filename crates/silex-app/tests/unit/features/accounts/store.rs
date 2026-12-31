//! `AccountStoreState` 实体状态收敛、缓存清理与异步任务取消白盒单元测试。

use std::future::pending;
use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use gpui_kit::{AppContext, Context, RenderImage, Task, TestAppContext};
use image::{DynamicImage, Frame, ImageFormat, Rgba, RgbaImage};
use silex_core::auth::{AccountKind, AccountSummary, VaultMode};
use silex_skin::SkinTexture;
use uuid::Uuid;

use super::{AccountStoreState, AddAccountTab, AuthFlowState};

/// 在被丢弃时将原子哨兵置为 `true`，用于验证异步任务是否立即被 Drop 取消。
struct DropSentinel(Arc<AtomicBool>);

impl Drop for DropSentinel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// 构造测试用账号摘要。
fn sample_account(record_id: Uuid, username: &str, kind: AccountKind) -> AccountSummary {
    AccountSummary {
        record_id,
        username: username.to_owned(),
        profile_uuid: Uuid::new_v4(),
        kind,
        skin_url: None,
        token_expires_at: None,
        offline_skin_id: None,
        offline_skin_variant: None,
    }
}

/// 构造测试用头像 `RenderImage`。
fn sample_avatar_image() -> Arc<RenderImage> {
    let img = RgbaImage::from_pixel(8, 8, Rgba([64, 128, 192, 255]));
    Arc::new(RenderImage::new(vec![Frame::new(img)]))
}

/// 构造合法的 64x64 测试皮肤纹理。
fn sample_skin_texture() -> Option<SkinTexture> {
    let img = RgbaImage::from_pixel(64, 64, Rgba([120, 180, 220, 255]));
    let mut png_bytes = Vec::new();
    let mut cursor = Cursor::new(&mut png_bytes);
    DynamicImage::ImageRgba8(img)
        .write_to(&mut cursor, ImageFormat::Png)
        .ok()?;
    SkinTexture::from_image_bytes(&png_bytes).ok()
}

/// 生成一个挂起且持有 Drop 哨兵的异步任务。
fn spawn_pending_auth_task(cx: &mut Context<AccountStoreState>) -> (Task<()>, Arc<AtomicBool>) {
    let dropped = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&dropped);
    let task = cx.spawn(async move |_, _| {
        let _sentinel = DropSentinel(flag);
        pending::<()>().await;
    });
    (task, dropped)
}

#[gpui_kit::test]
fn apply_snapshot_prunes_removed_caches_falls_back_active_and_switches_vault_mode(
    cx: &mut TestAppContext,
) {
    let store = cx.new(|_| AccountStoreState::new());
    let notify_count = Arc::new(AtomicUsize::new(0));
    let notify_counter = Arc::clone(&notify_count);
    let _sub = cx.update(|cx| {
        cx.observe(&store, move |_, _| {
            notify_counter.fetch_add(1, Ordering::SeqCst);
        })
    });

    let id_a = Uuid::new_v4();
    let id_b = Uuid::new_v4();
    let acc_a = sample_account(id_a, "Steve", AccountKind::Microsoft);
    let acc_b = sample_account(id_b, "Alex", AccountKind::Offline);

    let tex_a = sample_skin_texture();
    let tex_b = sample_skin_texture();
    assert!(tex_a.is_some());
    assert!(tex_b.is_some());

    // 写入两个账号的皮肤缓存与失败标记，并应用初始快照
    store.update(cx, |state, cx| {
        state.skin_avatars.insert(id_a, sample_avatar_image());
        state.skin_avatars.insert(id_b, sample_avatar_image());
        if let (Some(ta), Some(tb)) = (tex_a, tex_b) {
            state.skin_textures.insert(id_a, ta);
            state.skin_textures.insert(id_b, tb);
        }
        state.skin_failed.insert(id_a);
        state.skin_failed.insert(id_b);
        state.apply_snapshot(
            vec![acc_a.clone(), acc_b],
            Some(id_b),
            VaultMode::Persistent,
            cx,
        );
    });

    assert_eq!(notify_count.load(Ordering::SeqCst), 1);
    store.read_with(cx, |state, _| {
        assert_eq!(state.active_account().map(|a| a.record_id), Some(id_b));
        assert!(state.avatar_image(id_a).is_some());
        assert!(state.avatar_image(id_b).is_some());
        assert!(state.skin_texture(id_a).is_some());
        assert!(state.skin_texture(id_b).is_some());
        assert!(state.skin_failed.contains(&id_a));
        assert!(state.skin_failed.contains(&id_b));
        assert!(!state.is_keyring_unavailable());
    });

    // 快照移除 id_b，同时 active_account_id 仍指向已删账号 id_b
    store.update(cx, |state, cx| {
        state.apply_snapshot(vec![acc_a], Some(id_b), VaultMode::Persistent, cx);
    });

    assert_eq!(notify_count.load(Ordering::SeqCst), 2);
    store.read_with(cx, |state, _| {
        // 已删账号的头像、纹理与失败标记均被清理，保留账号缓存不受影响
        assert!(state.avatar_image(id_b).is_none());
        assert!(state.skin_texture(id_b).is_none());
        assert!(!state.skin_failed.contains(&id_b));
        assert!(state.avatar_image(id_a).is_some());
        assert!(state.skin_texture(id_a).is_some());
        assert!(state.skin_failed.contains(&id_a));
        // 活跃账号指向已删 ID 时安全回落至列表首项
        assert_eq!(state.active_account().map(|a| a.record_id), Some(id_a));
    });

    // Keyring 不可用失败应切换为内存会话模式并触发观察者通知
    store.update(cx, |state, cx| {
        state.fail_auth_flow("keyring unavailable".to_owned(), true, cx);
    });

    assert_eq!(notify_count.load(Ordering::SeqCst), 3);
    store.read_with(cx, |state, _| {
        assert_eq!(state.vault_mode, VaultMode::InMemorySession);
        assert!(state.is_keyring_unavailable());
        assert!(matches!(state.auth_flow, AuthFlowState::Idle));
        assert_eq!(state.last_error.as_deref(), Some("keyring unavailable"));
    });
}

#[gpui_kit::test]
fn auth_task_is_dropped_on_tab_switch_overwrite_and_modal_close(cx: &mut TestAppContext) {
    let store = cx.new(|_| AccountStoreState::new());
    let notify_count = Arc::new(AtomicUsize::new(0));
    let notify_counter = Arc::clone(&notify_count);
    let _sub = cx.update(|cx| {
        cx.observe(&store, move |_, _| {
            notify_counter.fetch_add(1, Ordering::SeqCst);
        })
    });

    // 打开添加账号弹窗并绑定第一个挂起任务
    let dropped_first = store.update(cx, |state, cx| {
        state.open_add_modal(AddAccountTab::Microsoft, cx);
        let (task, dropped) = spawn_pending_auth_task(cx);
        state.bind_auth_task(task, cx);
        dropped
    });
    cx.run_until_parked();

    assert!(!dropped_first.load(Ordering::SeqCst));
    let after_bind_first = notify_count.load(Ordering::SeqCst);
    assert!(after_bind_first >= 1);
    store.read_with(cx, |state, _| {
        assert!(state.add_modal_open);
        assert!(state.is_busy());
    });

    // 切换登录标签页时旧任务应被取消，推进执行器后完成 Drop，认证流回到 Idle
    store.update(cx, |state, cx| {
        state.set_add_tab(AddAccountTab::Yggdrasil, cx);
    });
    cx.run_until_parked();

    assert!(dropped_first.load(Ordering::SeqCst));
    let after_tab_switch = notify_count.load(Ordering::SeqCst);
    assert!(after_tab_switch > after_bind_first);
    store.read_with(cx, |state, _| {
        assert_eq!(state.add_tab, AddAccountTab::Yggdrasil);
        assert!(matches!(state.auth_flow, AuthFlowState::Idle));
        assert!(!state.is_busy());
    });

    // 绑定第二个任务并运行至挂起态，随后用第三个任务覆盖
    let dropped_second = store.update(cx, |state, cx| {
        let (task, dropped) = spawn_pending_auth_task(cx);
        state.bind_auth_task(task, cx);
        dropped
    });
    cx.run_until_parked();
    assert!(!dropped_second.load(Ordering::SeqCst));
    let after_bind_second = notify_count.load(Ordering::SeqCst);

    let dropped_third = store.update(cx, |state, cx| {
        let (task, dropped) = spawn_pending_auth_task(cx);
        state.bind_auth_task(task, cx);
        dropped
    });
    cx.run_until_parked();

    assert!(dropped_second.load(Ordering::SeqCst));
    assert!(!dropped_third.load(Ordering::SeqCst));
    let after_overwrite = notify_count.load(Ordering::SeqCst);
    assert!(after_overwrite > after_bind_second);

    // 关闭弹窗应取消第三个任务并复位状态
    store.update(cx, |state, cx| {
        state.close_add_modal(cx);
    });
    cx.run_until_parked();

    assert!(dropped_third.load(Ordering::SeqCst));
    let after_close = notify_count.load(Ordering::SeqCst);
    assert!(after_close > after_overwrite);
    store.read_with(cx, |state, _| {
        assert!(!state.add_modal_open);
        assert!(matches!(state.auth_flow, AuthFlowState::Idle));
        assert!(!state.is_busy());
    });

    // 重复关闭弹窗不应产生冗余通知
    store.update(cx, |state, cx| {
        state.close_add_modal(cx);
    });
    assert_eq!(notify_count.load(Ordering::SeqCst), after_close);
}
