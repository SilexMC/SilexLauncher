//! 无边框窗口右上角极简三键控制区（最小化 / 最大化还原 / 关闭）。

use gpui_kit::assets::IconName;
use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    WindowControlArea, div, px,
};

use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 渲染窗口最小化、最大化/还原与关闭三键。
pub(super) fn render_window_controls(cx: &App, is_maximized: bool) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let (max_icon, max_px) = if is_maximized {
        (IconName::WindowRestore, 13.0)
    } else {
        (IconName::Square, 11.0)
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .child(render_win_btn(
            "win-minimize",
            IconName::Minus,
            13.0,
            false,
            WindowControlArea::Min,
            tokens,
            |window, _| window.minimize_window(),
        ))
        .child(render_win_btn(
            "win-maximize",
            max_icon,
            max_px,
            false,
            WindowControlArea::Max,
            tokens,
            |window, _| {
                if window.is_fullscreen() {
                    window.toggle_fullscreen();
                } else {
                    window.zoom_window();
                }
            },
        ))
        .child(render_win_btn(
            "win-close",
            IconName::X,
            13.0,
            true,
            WindowControlArea::Close,
            tokens,
            |_, cx| cx.quit(),
        ))
}

fn render_win_btn(
    id: &'static str,
    icon: IconName,
    icon_px: f32,
    is_close: bool,
    control_area: WindowControlArea,
    tokens: ThemeTokens,
    on_click: impl Fn(&mut gpui_kit::Window, &mut App) + 'static,
) -> impl IntoElement {
    let (hover_bg, hover_fg): (gpui_kit::Hsla, gpui_kit::Hsla) = if is_close {
        (tokens.status_danger_solid, gpui_kit::rgb(0xFFFFFF).into())
    } else {
        (tokens.surface_item_hover, tokens.text_strong)
    };

    div()
        .id(id)
        .group(id)
        .w(px(30.0))
        .h(px(28.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(LayoutTokens::radius_xs())
        .cursor_pointer()
        .window_control_area(control_area)
        .hover(move |s| s.bg(hover_bg))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_click(window, cx);
        })
        .child(
            gpui_kit::svg()
                .path(icon.path())
                .size(px(icon_px))
                .text_color(tokens.text_secondary)
                .group_hover(id, move |s| s.text_color(hover_fg)),
        )
}
