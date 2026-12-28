//! 3D 皮肤衣柜全幅舞台页面（`WardrobePage`）。
//!
//! 全局共享皮肤陈列厅，占满顶栏下方完整工作区：
//! - 继承应用全局主题色与毛玻璃/背景材质，与顶栏浑然一体；
//! - 中央舞台：C 位为大尺寸唯一实时 3D 软光栅视口，左右按景深无限线性延展（复用磁盘 WebP 快照），最右侧尽头自然露出 `[+]` 人形剪影；
//! - 导航与动感反馈：点按/长按 `<` / `>` 带物理按压回弹与两段加速快翻，切换时触发弹簧位移与 3D 角色摆动入场；
//! - 底部控制区：左右散落极简胶囊，居中皮肤名称支持双击原地重命名。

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

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AppContext, Context, Entity, ExternalPaths, InteractiveElement, IntoElement, ParentElement,
    Render, ScrollDelta, ScrollEvent, Styled, Subscription, Window, div, px,
};
use silex_core::skin::{RemoteCape, SavedSkin, SkinModelVariant, SkinPreviewCache, SkinStore};
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::state::AppState;
use crate::ui::skin_viewport::SkinViewport;
use crate::ui::theme::{LayoutTokens, SilexTheme};

/// 后台离线 3D WebP 缩略图渲染最大并发数（防止一次性导入大量皮肤时占满 CPU）。
const MAX_CONCURRENT_SNAPSHOT_TASKS: usize = 2;
/// 滚轮切换防抖间隔（毫秒），避免高灵敏度滚轮一次跳过太多皮肤。
const WHEEL_STEP_COOLDOWN_MS: u128 = 110;

/// 3D 皮肤衣柜主页面视图。
pub(crate) struct WardrobePage {
    pub(super) viewport: Entity<SkinViewport>,
    pub(super) store: Option<SkinStore>,
    pub(super) preview_cache: Option<SkinPreviewCache>,
    pub(super) skins: Vec<SavedSkin>,
    pub(super) selected_id: Option<Uuid>,
    /// 已就绪的磁盘 WebP 缩略图路径映射（Key = `SavedSkin::preview_cache_key()`）。
    pub(super) preview_paths: HashMap<String, PathBuf>,
    /// 正在后台渲染中的缓存键集合，避免重复派发同一任务。
    pub(super) in_flight_keys: HashSet<String>,
    /// 后台限流信号量。
    pub(super) render_semaphore: Arc<Semaphore>,
    /// 是否正在同步当前活跃账号的远端皮肤与披风。
    pub(super) syncing_account: bool,
    /// 是否正在将皮肤上传应用到当前活跃账号。
    pub(super) uploading_skin: bool,
    /// 当前活跃正版/外置账号拥有的远端披风列表。
    pub(super) remote_capes: Vec<RemoteCape>,
    /// 正版账号当前激活的披风 ID。
    pub(super) active_cape_id: Option<String>,
    /// 已执行过自动同步的账号 ID（切号时自动刷新）。
    pub(super) synced_account_id: Option<Uuid>,
    /// 当前活跃账号远端已应用的皮肤 ID（用于判断是否发生变更以决定是否显示「应用」按钮）。
    pub(super) account_applied_skin_id: Option<Uuid>,
    /// 当前活跃账号远端已应用的模型变体（Classic / Slim）。
    pub(super) account_applied_variant: Option<SkinModelVariant>,
    /// 当前活跃账号所属认证服务器是否支持通过 API 上传皮肤（`None` 表示尚未探测完成）。
    pub(super) remote_upload_supported: Option<bool>,
    /// 正版多披风选择浮层是否展开。
    pub(super) cape_popover_open: bool,
    /// 当前长按快翻方向（`-1` 向左，`1` 向右，`None` 空闲）。
    pub(super) nav_hold_dir: Option<i8>,
    /// 长按快翻会话代际号，用于安全取消过期的定时器循环。
    pub(super) nav_hold_epoch: u64,
    /// 短按/触发导航时的瞬时物理按压反馈（方向 + 截止时间）。
    pub(super) nav_press_flash: Option<(i8, Instant)>,
    /// 轮播切换弹簧动效代际号（每次切换递增以触发新一段平滑滑入）。
    pub(super) slide_epoch: u64,
    /// 最近一次切换方向（`1` 向右翻，` -1` 向左翻，`0` 无方向）。
    pub(super) slide_dir: i8,
    /// 上一次滚轮切屏时间戳（防抖）。
    pub(super) last_wheel_step_at: Option<Instant>,
    /// 双击皮肤名称时的原地编辑输入框实体。
    pub(super) rename_input: Entity<InputState>,
    /// 正在原地编辑名称的皮肤 ID。
    pub(super) renaming_skin_id: Option<Uuid>,
    _rename_sub: Subscription,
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
            store,
            preview_cache,
            skins,
            selected_id,
            preview_paths: HashMap::new(),
            in_flight_keys: HashSet::new(),
            render_semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_SNAPSHOT_TASKS)),
            syncing_account: false,
            uploading_skin: false,
            remote_capes: Vec::new(),
            active_cape_id: None,
            synced_account_id: None,
            account_applied_skin_id: None,
            account_applied_variant: None,
            remote_upload_supported: None,
            cape_popover_open: false,
            nav_hold_dir: None,
            nav_hold_epoch: 0,
            nav_press_flash: None,
            slide_epoch: 0,
            slide_dir: 0,
            last_wheel_step_at: None,
            rename_input,
            renaming_skin_id: None,
            _rename_sub: rename_sub,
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
        page
    }

    /// 离开衣柜页时调用，立即停止长按翻阅并释放 3D 视口持有的 GPU 纹理与 CPU 帧缓冲。
    pub(crate) fn release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_nav_hold(cx);
        self.renaming_skin_id = None;
        self.cape_popover_open = false;
        self.viewport.update(cx, |vp, cx| vp.release(window, cx));
    }

    fn handle_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.skins.len() <= 1 || self.renaming_skin_id.is_some() {
            return;
        }
        if self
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
            self.last_wheel_step_at = Some(Instant::now());
        }
    }
}

impl Render for WardrobePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_if_account_changed(cx);
        let tokens = SilexTheme::tokens(cx);

        // 清理已过期的按钮按压瞬时脉冲；未过期则请求下一帧以平滑回弹
        if let Some((_, until)) = self.nav_press_flash {
            if Instant::now() >= until {
                self.nav_press_flash = None;
            } else {
                window.request_animation_frame();
            }
        }

        div()
            .id("wardrobe-stage-dropzone")
            .size_full()
            .px(px(24.0))
            .pt(px(14.0))
            .pb(px(18.0))
            .flex()
            .flex_col()
            .justify_between()
            .overflow_hidden()
            .on_scroll(cx.listener(Self::handle_scroll_wheel))
            .on_drop(cx.listener(|this, external: &ExternalPaths, _, cx| {
                this.import_external_paths(external.paths(), cx);
            }))
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style
                    .rounded(LayoutTokens::radius_hero())
                    .border_2()
                    .border_color(tokens.accent)
            })
            .child(self.render_stage_carousel(window, cx))
            .child(self.render_bottom_dock(window, cx))
    }
}
