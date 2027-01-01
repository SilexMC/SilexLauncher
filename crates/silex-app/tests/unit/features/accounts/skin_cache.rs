//! 账号皮肤字节即时刷新（`apply_account_skin_bytes`）与缓存一致性白盒单元测试。

use std::io::Cursor;

use gpui_kit::{AppContext, TestAppContext};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use silex_core::auth::{AccountKind, AccountSummary, VaultMode};
use uuid::Uuid;

use super::{AccountStoreGlobal, AccountStoreState, apply_account_skin_bytes};

/// 构造测试用账号摘要。
fn sample_account(record_id: Uuid, skin_url: Option<&str>) -> AccountSummary {
    AccountSummary {
        record_id,
        username: "Steve".to_owned(),
        profile_uuid: Uuid::new_v4(),
        kind: AccountKind::Microsoft,
        skin_url: skin_url.map(str::to_owned),
        token_expires_at: None,
        offline_skin_id: None,
        offline_skin_variant: None,
    }
}

/// 生成合法的 64x64 纯色皮肤 PNG 字节。
fn sample_skin_png_bytes(rgba: [u8; 4]) -> Vec<u8> {
    let img = RgbaImage::from_pixel(64, 64, Rgba(rgba));
    let mut png_bytes = Vec::new();
    let mut cursor = Cursor::new(&mut png_bytes);
    DynamicImage::ImageRgba8(img)
        .write_to(&mut cursor, ImageFormat::Png)
        .expect("编码测试皮肤 PNG 失败");
    png_bytes
}

#[gpui_kit::test]
fn apply_account_skin_bytes_updates_avatar_texture_and_skin_url(cx: &mut TestAppContext) {
    let record_id = Uuid::new_v4();
    let store = cx.new(|_| AccountStoreState::new());
    cx.update(|cx| {
        cx.set_global(AccountStoreGlobal {
            store: store.clone(),
        });
        store.update(cx, |state, cx| {
            state.apply_snapshot(
                vec![sample_account(
                    record_id,
                    Some("https://old.example/skin.png"),
                )],
                Some(record_id),
                VaultMode::Persistent,
                cx,
            );
            state.skin_failed.insert(record_id);
            state.skin_in_flight.insert(record_id);
        });
    });

    // 传入合法 PNG 字节与新 skin_url：立即刷新头像、纹理与 skin_url，并清除失败与在途标记
    let png_v1 = sample_skin_png_bytes([200, 50, 50, 255]);
    let applied = cx.update(|cx| {
        apply_account_skin_bytes(
            cx,
            record_id,
            &png_v1,
            Some(Some("https://new.example/skin.png".to_owned())),
        )
    });
    assert!(applied);

    store.read_with(cx, |state, _| {
        assert!(state.avatar_image(record_id).is_some());
        assert!(state.skin_texture(record_id).is_some());
        assert!(!state.skin_failed.contains(&record_id));
        assert!(!state.skin_in_flight.contains(&record_id));
        assert_eq!(
            state
                .active_account()
                .and_then(|acc| acc.skin_url.as_deref()),
            Some("https://new.example/skin.png")
        );
    });

    // 传入 new_skin_url = None 时保留原有 skin_url
    let png_v2 = sample_skin_png_bytes([50, 200, 50, 255]);
    let applied_keep_url = cx.update(|cx| apply_account_skin_bytes(cx, record_id, &png_v2, None));
    assert!(applied_keep_url);
    store.read_with(cx, |state, _| {
        assert_eq!(
            state
                .active_account()
                .and_then(|acc| acc.skin_url.as_deref()),
            Some("https://new.example/skin.png")
        );
    });

    // 传入非法字节返回 false 且不破坏已存在的缓存
    let invalid_applied = cx.update(|cx| {
        apply_account_skin_bytes(
            cx,
            record_id,
            b"not-a-valid-png",
            Some(Some("https://broken.example/skin.png".to_owned())),
        )
    });
    assert!(!invalid_applied);
    store.read_with(cx, |state, _| {
        assert!(state.avatar_image(record_id).is_some());
        assert_eq!(
            state
                .active_account()
                .and_then(|acc| acc.skin_url.as_deref()),
            Some("https://new.example/skin.png")
        );
    });
}
