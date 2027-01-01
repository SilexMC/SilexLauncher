//! `WardrobePage` 账号切换盔甲隔离、初始预渲染与缺失皮肤清理白盒单元测试。

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use gpui_kit::{AppContext, TestAppContext};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use silex_core::auth::{AccountKind, AccountSummary, VaultMode};
use silex_core::config::{AppConfig, LauncherPaths};
use silex_core::skin::{SavedArmorLoadout, SavedArmorSlot, SkinModelVariant, SkinStore};
use silex_skin::SkinTexture;
use uuid::Uuid;

use super::WardrobePage;
use crate::app::AppState;
use crate::features::accounts::{AccountStoreGlobal, AccountStoreState};
use crate::infra::i18n::AppLocale;
use crate::ui::theme::SilexTheme;

/// 临时测试目录 RAII 守卫。
struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("创建临时测试目录失败");
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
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

/// 构造一套仅穿戴钻石头盔的测试盔甲穿搭。
fn diamond_helmet_loadout() -> SavedArmorLoadout {
    SavedArmorLoadout {
        slots: [
            SavedArmorSlot {
                material_id: Some("diamond".to_owned()),
                trim_pattern_id: None,
                trim_material_id: None,
                leather_color: None,
                enchanted: false,
            },
            SavedArmorSlot::default(),
            SavedArmorSlot::default(),
            SavedArmorSlot::default(),
        ],
    }
}

/// 构造测试用离线账号摘要。
fn offline_account(
    record_id: Uuid,
    username: &str,
    offline_skin_id: Option<Uuid>,
) -> AccountSummary {
    AccountSummary {
        record_id,
        username: username.to_owned(),
        profile_uuid: Uuid::new_v4(),
        kind: AccountKind::Offline,
        skin_url: None,
        token_expires_at: None,
        offline_skin_id,
        offline_skin_variant: offline_skin_id.map(|_| SkinModelVariant::Classic),
    }
}

/// 初始化测试用 `AppState`（挂载独立临时 `LauncherPaths`）与 `AccountStoreGlobal`。
fn init_wardrobe_test_globals(
    cx: &mut TestAppContext,
    root: &Path,
) -> (LauncherPaths, gpui_kit::Entity<AccountStoreState>) {
    let paths = LauncherPaths::from_root(root);
    paths.ensure_base_dirs().expect("初始化临时启动器目录失败");

    let account_store = cx.new(|_| AccountStoreState::new());
    cx.update(|cx| {
        gpui_kit::component::init(cx);
        let config = AppConfig::with_default_minecraft_dir(paths.data_dir.join(".minecraft"));
        SilexTheme::init_from_config(cx, &config.theme);
        let _ = AppState::init_with_config(cx, AppLocale::ZhCn, config, Some(paths.clone()));
        cx.set_global(AccountStoreGlobal {
            store: account_store.clone(),
        });
    });

    (paths, account_store)
}

#[gpui_kit::test]
fn wardrobe_init_with_active_account_skin_does_not_leak_first_skin_armor(cx: &mut TestAppContext) {
    let temp = TempDirGuard::new("silex-wardrobe-init");
    let (paths, account_store) = init_wardrobe_test_globals(cx, &temp.0);

    // 皮肤库第 0 个皮肤保存了钻石头盔穿搭
    let skin_store = SkinStore::from_paths(&paths);
    let first_skin = skin_store
        .import_png_bytes(
            "FirstWithArmor",
            &sample_skin_png_bytes([180, 60, 60, 255]),
            SkinModelVariant::Classic,
        )
        .expect("导入第 0 个测试皮肤失败")
        .skin;
    skin_store
        .set_armor_loadout(first_skin.id, Some(diamond_helmet_loadout()))
        .expect("保存第 0 个皮肤盔甲穿搭失败");

    // 当前活跃账号是未绑定第 0 个皮肤的离线账号，但已有预缓存的账号纹理
    let active_id = Uuid::new_v4();
    let cached_tex = SkinTexture::from_image_bytes(&sample_skin_png_bytes([60, 180, 60, 255]))
        .expect("解析测试皮肤纹理失败");
    account_store.update(cx, |state, cx| {
        state.apply_snapshot(
            vec![offline_account(active_id, "NoArmorUser", None)],
            Some(active_id),
            VaultMode::Persistent,
            cx,
        );
        state.skin_textures.insert(active_id, cached_tex);
    });

    let window = cx.add_window(WardrobePage::new);
    window
        .read_with(cx, |page, _| {
            assert!(
                !page.armor.has_any_equipped(),
                "使用活跃账号预缓存纹理初始化时不应错穿第 0 个皮肤的盔甲"
            );
        })
        .expect("读取测试衣柜窗口失败");
}

#[gpui_kit::test]
fn wardrobe_switch_account_clears_transient_armor_without_overwriting_saved_loadout(
    cx: &mut TestAppContext,
) {
    let temp = TempDirGuard::new("silex-wardrobe-switch");
    let (paths, account_store) = init_wardrobe_test_globals(cx, &temp.0);

    let skin_store = SkinStore::from_paths(&paths);
    let skin_a = skin_store
        .import_png_bytes(
            "SkinA",
            &sample_skin_png_bytes([180, 80, 80, 255]),
            SkinModelVariant::Classic,
        )
        .expect("导入皮肤 A 失败")
        .skin;
    skin_store
        .set_armor_loadout(skin_a.id, Some(diamond_helmet_loadout()))
        .expect("保存皮肤 A 盔甲穿搭失败");

    let skin_b = skin_store
        .import_png_bytes(
            "SkinB",
            &sample_skin_png_bytes([80, 80, 180, 255]),
            SkinModelVariant::Classic,
        )
        .expect("导入皮肤 B 失败")
        .skin;

    let acc_a_id = Uuid::new_v4();
    let acc_b_id = Uuid::new_v4();
    let acc_a = offline_account(acc_a_id, "UserA", Some(skin_a.id));
    let acc_b = offline_account(acc_b_id, "UserB", Some(skin_b.id));

    account_store.update(cx, |state, cx| {
        state.apply_snapshot(
            vec![acc_a.clone(), acc_b.clone()],
            Some(acc_a_id),
            VaultMode::Persistent,
            cx,
        );
    });

    let window = cx.add_window(WardrobePage::new);
    window
        .update(cx, |page, _, _| {
            // 确认账号 A 加载了皮肤 A 的盔甲，并模拟用户打开了外观面板
            assert!(page.armor.has_any_equipped());
            page.armor.panel_open = true;
        })
        .expect("更新测试衣柜窗口失败");

    // 右上角切换到账号 B（绑定了无盔甲的皮肤 B）
    account_store.update(cx, |state, cx| {
        state.apply_snapshot(
            vec![acc_a, acc_b],
            Some(acc_b_id),
            VaultMode::Persistent,
            cx,
        );
    });

    window
        .update(cx, |page, _, cx| {
            page.sync_if_account_changed(cx);
            assert!(!page.armor.panel_open, "切号后应立即关闭外观面板");
            assert!(
                !page.armor.has_any_equipped(),
                "切号到无盔甲账号 B 后不应残留账号 A 的盔甲"
            );
        })
        .expect("校验切号后衣柜状态失败");

    // 校验皮肤 A 已持久化的盔甲穿搭完好无损，未被切号时的清空操作覆盖
    let reloaded = skin_store.load_skins().expect("重新加载皮肤库失败");
    let persisted_a = reloaded
        .into_iter()
        .find(|s| s.id == skin_a.id)
        .expect("应保留皮肤 A");
    assert_eq!(persisted_a.armor_loadout, Some(diamond_helmet_loadout()));
}

#[gpui_kit::test]
fn wardrobe_apply_missing_skin_clears_viewport_and_resets_armor(cx: &mut TestAppContext) {
    let temp = TempDirGuard::new("silex-wardrobe-missing");
    let (paths, account_store) = init_wardrobe_test_globals(cx, &temp.0);

    let skin_store = SkinStore::from_paths(&paths);
    let skin_a = skin_store
        .import_png_bytes(
            "SkinWithArmor",
            &sample_skin_png_bytes([120, 120, 200, 255]),
            SkinModelVariant::Classic,
        )
        .expect("导入测试皮肤失败")
        .skin;
    skin_store
        .set_armor_loadout(skin_a.id, Some(diamond_helmet_loadout()))
        .expect("保存测试皮肤盔甲失败");

    let acc_id = Uuid::new_v4();
    account_store.update(cx, |state, cx| {
        state.apply_snapshot(
            vec![offline_account(acc_id, "UserA", Some(skin_a.id))],
            Some(acc_id),
            VaultMode::Persistent,
            cx,
        );
    });

    let window = cx.add_window(WardrobePage::new);
    window
        .update(cx, |page, _, cx| {
            assert!(page.armor.has_any_equipped());
            let missing_id = Uuid::new_v4();
            page.library.selected_id = Some(missing_id);
            page.apply_skin_to_viewport(missing_id, cx);
            assert!(
                !page.armor.has_any_equipped(),
                "目标皮肤不存在时应清空旧盔甲，不得早退残留"
            );
        })
        .expect("校验缺失皮肤清理失败");
}
