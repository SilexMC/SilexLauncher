//! 3D 皮肤衣柜全幅舞台页面（`WardrobePage`）。
//!
//! 全局共享皮肤陈列厅，占满顶栏下方完整工作区：
//! - 继承应用全局主题色与毛玻璃/背景材质，与顶栏浑然一体；
//! - 中央舞台：C 位为大尺寸唯一实时 3D 软光栅视口，左右按景深无限线性延展（复用磁盘 WebP 快照），最右侧尽头自然露出 `[+]` 人形剪影；
//! - 导航与动感反馈：点按/长按 `<` / `>` 带物理按压回弹与两段加速快翻，切换时触发弹簧位移与 3D 角色摆动入场；
//! - 底部控制区：左右散落极简胶囊，居中皮肤名称支持双击原地重命名。

mod armor;
mod armor_grid;
mod armor_panel;
mod armor_trim_grid;
mod cards;
mod dock;
mod dock_controls;
mod library;
mod library_view;
mod stage;
mod sync;
mod sync_tasks;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext, Context, Entity, ExternalPaths, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Render, ScrollDelta, ScrollEvent, Styled,
    Subscription, Task, Window, div, px,
};
use rust_i18n::t;
use silex_core::skin::{RemoteCape, SavedSkin, SkinModelVariant, SkinPreviewCache, SkinStore};
use tokio::sync::Semaphore;
use uuid::Uuid;

use self::armor::WardrobeArmorState;

use crate::app::AppState;
use crate::ui::skin_viewport::SkinViewport;
use crate::ui::theme::SilexTheme;
use crate::ui::widgets::DropOverlay;

/// 后台离线 3D WebP 缩略图渲染最大并发数（防止一次性导入大量皮肤时占满 CPU）。
const MAX_CONCURRENT_SNAPSHOT_TASKS: usize = 2;
/// 滚轮切换防抖间隔（毫秒），避免高灵敏度滚轮一次跳过太多皮肤。
const WHEEL_STEP_COOLDOWN_MS: u128 = 110;

/// 皮肤库存储、当前选中态与离线 WebP 缩略图后台缓存态。
struct WardrobeLibraryState {
    store: Option<SkinStore>,
    preview_cache: Option<SkinPreviewCache>,
    skins: Vec<SavedSkin>,
    selected_id: Option<Uuid>,
    /// 已就绪的磁盘 WebP 缩略图路径映射（Key = `SavedSkin::preview_cache_key()`）。
    preview_paths: HashMap<String, PathBuf>,
    /// 正在后台渲染中的缓存键集合，避免重复派发同一任务。
    in_flight_keys: HashSet<String>,
    /// 后台限流信号量。
    render_semaphore: Arc<Semaphore>,
}

/// 活跃账号的皮肤与披风远端同步、上传异步态。
#[derive(Default)]
struct WardrobeAccountSyncState {
    /// 是否正在同步当前活跃账号的远端皮肤与披风。
    syncing: bool,
    /// 是否正在将皮肤上传应用到当前活跃账号。
    uploading: bool,
    /// 当前活跃正版/外置账号拥有的远端披风列表。
    remote_capes: Vec<RemoteCape>,
    /// 正版账号当前激活的披风 ID。
    active_cape_id: Option<String>,
    /// 已执行过自动同步的账号 ID（切号时自动刷新）。
    synced_account_id: Option<Uuid>,
    /// 当前活跃账号远端已应用的皮肤 ID（用于判断是否发生变更以决定是否显示「应用」按钮）。
    applied_skin_id: Option<Uuid>,
    /// 当前活跃账号远端已应用的模型变体（Classic / Slim）。
    applied_variant: Option<SkinModelVariant>,
    /// 当前活跃账号所属认证服务器是否支持通过 API 上传皮肤（`None` 表示尚未探测完成）。
    remote_upload_supported: Option<bool>,
    /// 账号同步代际编号（切号或发起新同步时递增，防止过期异步响应回写覆盖新账号状态）。
    sync_epoch: u64,
    /// 在途的远端皮肤/披风同步任务句柄（新任务覆盖或切号时自动取消旧任务）。
    sync_task: Option<Task<()>>,
    /// 在途的皮肤上传/离线绑定任务句柄（新任务覆盖或切号时自动取消旧任务）。
    upload_task: Option<Task<()>>,
    /// 在途的正版披风切换任务句柄（新任务覆盖或切号时自动取消旧任务）。
    cape_task: Option<Task<()>>,
}

/// 舞台轮播导航、长按快翻与弹簧动效防抖态。
#[derive(Default)]
struct WardrobeCarouselState {
    /// 当前长按快翻方向（`-1` 向左，`1` 向右，`None` 空闲）。
    nav_hold_dir: Option<i8>,
    /// 长按快翻会话代际号，用于安全取消过期的定时器循环。
    nav_hold_epoch: u64,
    /// 短按/触发导航时的瞬时物理按压反馈（方向 + 截止时间）。
    nav_press_flash: Option<(i8, Instant)>,
    /// 轮播切换弹簧动效代际号（每次切换递增以触发新一段平滑滑入）。
    slide_epoch: u64,
    /// 最近一次切换方向（`1` 向右翻，`-1` 向左翻，`0` 无方向）。
    slide_dir: i8,
    /// 上一次滚轮切屏时间戳（防抖）。
    last_wheel_step_at: Option<Instant>,
}

/// 皮肤名称双击原地重命名输入与订阅态。
struct WardrobeRenameState {
    /// 双击皮肤名称时的原地编辑输入框实体。
    input: Entity<InputState>,
    /// 正在原地编辑名称的皮肤 ID。
    target_skin_id: Option<Uuid>,
    _subscription: Subscription,
}

/// 3D 皮肤衣柜主页面视图。
pub(crate) struct WardrobePage {
    viewport: Entity<SkinViewport>,
    library: WardrobeLibraryState,
    account_sync: WardrobeAccountSyncState,
    carousel: WardrobeCarouselState,
    rename: WardrobeRenameState,
    armor: WardrobeArmorState,
    focus_handle: FocusHandle,
}

impl WardrobePage {
    /// 构造衣柜页面并初始化单一 3D 视口、皮肤库存储与磁盘 WebP 快照缓存。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let viewport = cx.new(|cx| SkinViewport::new(window, cx));
        let rename_input = cx.new(|cx| InputState::new(window, cx));
        let rename_sub = cx.subscribe(&rename_input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.commit_rename(cx);
            }
        });

        let paths = cx
            .try_global::<AppState>()
            .and_then(|state| state.paths.clone());

        let (store, preview_cache) = match paths.as_ref() {
            Some(p) => (
                Some(SkinStore::from_paths(p)),
                Some(SkinPreviewCache::from_paths(p)),
            ),
            None => (None, None),
        };

        let skins = store
            .as_ref()
            .and_then(|s| s.load_skins().ok())
            .unwrap_or_default();

        let selected_id = skins.first().map(|s| s.id);

        let mut page = Self {
            viewport,
            library: WardrobeLibraryState {
                store,
                preview_cache,
                skins,
                selected_id,
                preview_paths: HashMap::new(),
                in_flight_keys: HashSet::new(),
                render_semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_SNAPSHOT_TASKS)),
            },
            account_sync: WardrobeAccountSyncState::default(),
            carousel: WardrobeCarouselState::default(),
            rename: WardrobeRenameState {
                input: rename_input,
                target_skin_id: None,
                _subscription: rename_sub,
            },
            armor: WardrobeArmorState::default(),
            focus_handle: cx.focus_handle().tab_stop(false),
        };

        let active_account_skin = cx
            .try_global::<crate::features::accounts::AccountStoreGlobal>()
            .and_then(|g| {
                let state = g.store.read(cx);
                let active = state.active_account()?;
                state.skin_texture(active.record_id)
            });
        if let Some(tex) = active_account_skin {
            page.viewport
                .update(cx, |vp, cx| vp.set_skin(tex, None, cx));
        } else if let Some(first_id) = selected_id {
            page.apply_skin_to_viewport(first_id, cx);
        }
        page.schedule_missing_previews(cx);
        page.cleanup_orphaned_previews_in_background(cx);
        page.sync_if_account_changed(cx);
        page.ensure_armor_catalog_loaded(false, cx);
        page
    }

    /// 离开衣柜页时调用，立即停止长按翻阅并释放 3D 视口持有的 GPU 纹理与 CPU 帧缓冲。
    pub(crate) fn release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_nav_hold(cx);
        self.rename.target_skin_id = None;
        self.armor.panel_open = false;
        self.armor.cape_menu_open = false;
        self.armor.load_task = None;
        self.armor.compose_task = None;
        if matches!(
            self.armor.catalog_state,
            armor::ArmorCatalogLoadState::Loading
        ) {
            self.armor.catalog_state = armor::ArmorCatalogLoadState::Idle;
        }
        self.viewport.update(cx, |vp, cx| vp.release(window, cx));
    }

    fn handle_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.armor.panel_open
            || self.library.skins.len() <= 1
            || self.rename.target_skin_id.is_some()
        {
            return;
        }
        if self
            .carousel
            .last_wheel_step_at
            .is_some_and(|t| t.elapsed().as_millis() < WHEEL_STEP_COOLDOWN_MS)
        {
            return;
        }

        let (dx, dy) = match event.delta {
            ScrollDelta::Lines(pt) => (pt.x, pt.y),
            ScrollDelta::Pixels(pt) => (f32::from(pt.x), f32::from(pt.y)),
        };

        let primary = if dx.abs() > dy.abs() { -dx } else { -dy };
        if primary.abs() < 0.1 {
            return;
        }
        let dir = if primary > 0.0 { 1 } else { -1 };
        if self.step_selection(dir, cx) {
            self.carousel.last_wheel_step_at = Some(Instant::now());
        }
    }
}

impl Render for WardrobePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_if_account_changed(cx);
        let tokens = SilexTheme::tokens(cx);

        // 清理已过期的按钮按压瞬时脉冲；未过期则请求下一帧以平滑回弹
        if let Some((_, until)) = self.carousel.nav_press_flash {
            if Instant::now() >= until {
                self.carousel.nav_press_flash = None;
            } else {
                window.request_animation_frame();
            }
        }

        let has_active_drag = cx.has_active_drag();

        div()
            .id("wardrobe-stage-dropzone")
            .group("wardrobe-stage-dropzone")
            .relative()
            .track_focus(&self.focus_handle)
            .size_full()
            .pt(px(14.0))
            .pb(px(18.0))
            .flex()
            .flex_col()
            .justify_between()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.close_cape_menu(cx);
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if event.keystroke.key == "escape" {
                    if this.armor.cape_menu_open {
                        this.close_cape_menu(cx);
                        cx.stop_propagation();
                    } else if this.armor.panel_open {
                        this.close_armor_panel(cx);
                        cx.stop_propagation();
                    }
                }
            }))
            .on_scroll(cx.listener(Self::handle_scroll_wheel))
            .on_drag_move::<ExternalPaths>(|_, window, _| {
                window.refresh();
            })
            .on_drop(cx.listener(|this, external: &ExternalPaths, _, cx| {
                this.close_cape_menu(cx);
                this.import_external_paths(external.paths(), cx);
            }))
            .child(self.render_stage_carousel(window, cx))
            .child(
                div()
                    .w_full()
                    .px(px(24.0))
                    .child(self.render_bottom_dock(window, cx)),
            )
            .when(has_active_drag, |root| {
                root.child(DropOverlay::new(
                    "wardrobe-stage-dropzone",
                    IconName::Image,
                    t!("wardrobe.drop_overlay_title").to_string(),
                    t!("wardrobe.drop_overlay_desc").to_string(),
                    tokens,
                ))
            })
    }
}

#[cfg(test)]
#[path = "../../tests/unit/features/wardrobe.rs"]
mod tests;
