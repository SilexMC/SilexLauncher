//! 3D 皮肤衣柜全幅页面（`WardrobePage`）。
//!
//! 入口位于顶栏右上角账号浮层菜单，占满顶栏下方完整工作区：
//! - 左侧：单一实时 3D 软光栅化预览视口 + 模型变体/披风/抗锯齿/视角复位控制条；
//! - 右侧：持久化皮肤库卡片网格（磁盘 WebP 离线 3D 快照缓存 + 后台限流渲染队列）与拖放/选择 PNG 导入。

mod account_bar;
mod account_sync;
mod cards;
mod library;
mod stage;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, px,
};
use silex_core::skin::{RemoteCape, SavedSkin, SkinPreviewCache, SkinStore};
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::components::SkinViewport;
use crate::state::AppState;

/// 后台离线 3D WebP 缩略图渲染最大并发数（防止一次性导入大量皮肤时占满 CPU）。
const MAX_CONCURRENT_SNAPSHOT_TASKS: usize = 2;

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
}

impl WardrobePage {
    /// 构造衣柜页面并初始化单一 3D 视口、皮肤库存储与磁盘 WebP 快照缓存。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let viewport = cx.new(|cx| SkinViewport::new(window, cx));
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
        };

        let active_account_skin = cx.try_global::<AppState>().and_then(|app| {
            let state = app.accounts.read(cx);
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

    /// 离开衣柜页时调用，立即释放 3D 视口持有的 GPU 纹理与 CPU 帧缓冲。
    pub(crate) fn release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.viewport.update(cx, |vp, cx| vp.release(window, cx));
    }
}

impl Render for WardrobePage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_if_account_changed(cx);
        div()
            .size_full()
            .p(px(20.0))
            .flex()
            .flex_row()
            .gap(px(20.0))
            .overflow_hidden()
            .child(self.render_left_stage(cx))
            .child(self.render_right_panel(cx))
    }
}
