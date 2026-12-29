//! 3D 皮肤衣柜底部控制坞主容器及活跃账号摘要读取工具。

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, IntoElement, ParentElement, Styled, Window, div, px};
use silex_core::auth::{AccountKind, AccountSummary};
use silex_core::skin::SkinModelVariant;

use super::WardrobePage;
use super::dock_controls;
use crate::features::accounts::AccountStoreGlobal;
use crate::ui::widgets::motion;

/// 读取当前全局活跃账号摘要。
pub(super) fn active_account_summary(cx: &Context<WardrobePage>) -> Option<AccountSummary> {
    let accounts_entity = cx.try_global::<AccountStoreGlobal>()?.store.clone();
    let accounts = accounts_entity.read(cx);
    let active_id = accounts.active_account_id?;
    accounts
        .accounts
        .iter()
        .find(|acc| acc.record_id == active_id)
        .cloned()
}

/// 当前活跃账号是否支持远端同步（正版或外置账号）。
pub(super) fn can_remote_sync(cx: &Context<WardrobePage>) -> bool {
    active_account_summary(cx).is_some_and(|acc| !matches!(acc.kind, AccountKind::Offline))
}

/// 当前是否存在活跃账号（正版、外置与离线账号均可在衣柜中应用皮肤）。
pub(super) fn can_apply_skin(cx: &Context<WardrobePage>) -> bool {
    active_account_summary(cx).is_some()
}

impl WardrobePage {
    /// 判断当前选中的皮肤或模型变体是否与活跃账号已应用的皮肤存在差异。
    pub(super) fn has_unapplied_account_changes(&self, cx: &Context<Self>) -> bool {
        if !can_apply_skin(cx) {
            return false;
        }
        let is_online = can_remote_sync(cx);
        if is_online
            && (self.account_sync.syncing
                || self.account_sync.remote_upload_supported == Some(false))
        {
            return false;
        }
        let Some(selected_id) = self.library.selected_id else {
            return false;
        };
        let current_variant = SkinModelVariant::from(self.viewport.read(cx).variant());
        match (
            self.account_sync.applied_skin_id,
            self.account_sync.applied_variant,
        ) {
            (Some(applied_id), Some(applied_var)) => {
                selected_id != applied_id || current_variant != applied_var
            }
            (Some(applied_id), None) => selected_id != applied_id,
            (None, _) => true,
        }
    }

    /// 渲染底部左右分散的极简控制区（左下角模型与披风/抗锯齿、居中双击改名、右下角应用/同步/复位/删除）。
    pub(super) fn render_bottom_dock(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_skin = self.active_index().and_then(|i| self.library.skins.get(i));

        // 名称随切换轻微方向滑入
        let (_, name_offset) = if self.carousel.slide_epoch > 0 && self.carousel.slide_dir != 0 {
            motion::keyed_entrance(
                "wardrobe-name-slide",
                self.carousel.slide_epoch,
                0,
                18.0 * (self.carousel.slide_dir as f32),
                220,
                window,
                cx,
            )
        } else {
            (1.0_f32, px(0.0))
        };

        let is_microsoft = active_account_summary(cx)
            .is_some_and(|acc| matches!(acc.kind, AccountKind::Microsoft));
        let has_remote_capes = is_microsoft && !self.account_sync.remote_capes.is_empty();
        let cape_popover = (self.account_sync.cape_popover_open && has_remote_capes)
            .then(|| dock_controls::render_cape_popover(self, cx));

        div()
            .w_full()
            .flex_shrink_0()
            .pt(px(6.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .when_some(cape_popover, |col, popover| col.child(popover))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    // 左下角：等权 flex_1 外层左对齐，确保中间皮肤名称严格几何居中
                    .child(dock_controls::render_left_controls(
                        self,
                        has_remote_capes,
                        cx,
                    ))
                    // 底部几何居中：纯皮肤名（双击无边框极简下划线原地编辑）
                    .child(dock_controls::render_center_name(
                        self,
                        active_skin,
                        name_offset,
                        cx,
                    ))
                    // 右下角：等权 flex_1 外层右对齐，确保与左下角胶囊对称且中间名称严格几何居中
                    .child(dock_controls::render_right_controls(self, cx)),
            )
    }
}
