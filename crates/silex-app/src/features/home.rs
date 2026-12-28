//! 主页：SilexLauncher 原创“极简双岛启动台”。
//!
//! 1:1 对照冻结原型 `DesignPrototype/src/pages/home.ts`：
//! 左侧 62% 纯净启动岛台 + 右侧 38% 最近实例切卡与右下角「灵动状态岛」。

mod activity_island;
mod activity_slides;
mod hero;
mod side_panel;

use gpui_kit::{App, IntoElement, ParentElement, Styled, Window, div, px, relative};

use crate::features::home::activity_island::render_activity_island;
use crate::features::home::hero::render_hero_stage;
use crate::features::home::side_panel::render_side_panel;

/// 渲染主页非对称双栏启动台。
pub(crate) fn render_home_page(window: &mut Window, cx: &mut App) -> impl IntoElement {
    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .px(px(28.0))
        .py(px(24.0))
        .flex()
        .flex_row()
        .gap(px(20.0))
        .child(render_hero_stage(window, cx))
        .child(
            div()
                .flex_basis(relative(0.38))
                .flex_grow(1.0)
                .min_w(px(280.0))
                .min_h_0()
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(render_side_panel(cx))
                .child(render_activity_island(window, cx)),
        )
}
