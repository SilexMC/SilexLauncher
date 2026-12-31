//! 无边框窗口右上角极简三键控制区（最小化 / 最大化还原 / 关闭）。

use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    WindowControlArea, div, px,
};

use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};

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
            WinBtnSpec {
                id: "win-minimize",
                icon: IconName::Minus,
                icon_px: 13.0,
                is_close: false,
                control_area: WindowControlArea::Min,
            },
            tokens,
            (!cfg!(target_os = "windows")).then_some(Box::new(
                |window: &mut gpui_kit::Window, _: &mut App| {
                    window.minimize_window();
                },
            ) as WinBtnHandler),
        ))
        .child(render_win_btn(
            WinBtnSpec {
                id: "win-maximize",
                icon: max_icon,
                icon_px: max_px,
                is_close: false,
                control_area: WindowControlArea::Max,
            },
            tokens,
            // Windows 下若在 on_click 中 stop_propagation()，会截断 WM_NCLBUTTONUP
            // 导致 gpui-fast-windows 无法走原生 HTMAXBUTTON（SW_MAXIMIZE <-> SW_NORMAL）切换；
            // 因此仅在非 Windows 平台绑定点击回调，Windows 全屏场景通过不阻断冒泡的方式兜底。
            if cfg!(target_os = "windows") {
                None
            } else {
                Some(Box::new(|window: &mut gpui_kit::Window, _: &mut App| {
                    if window.is_fullscreen() {
                        window.toggle_fullscreen();
                    } else {
                        window.zoom_window();
                    }
                }) as WinBtnHandler)
            },
        ))
        .child(render_win_btn(
            WinBtnSpec {
                id: "win-close",
                icon: IconName::X,
                icon_px: 13.0,
                is_close: true,
                control_area: WindowControlArea::Close,
            },
            tokens,
            Some(Box::new(|_: &mut gpui_kit::Window, cx: &mut App| {
                #[cfg(target_os = "windows")]
                {
                    // 推迟到当前窗口点击事件借用结束后再执行，避免重入 window.update 失败。
                    cx.defer(crate::shell::tray::hide_to_tray);
                }
                #[cfg(not(target_os = "windows"))]
                {
                    cx.quit();
                }
            }) as WinBtnHandler),
        ))
}

type WinBtnHandler = Box<dyn Fn(&mut gpui_kit::Window, &mut App) + 'static>;

#[derive(Clone, Copy)]
struct WinBtnSpec {
    id: &'static str,
    icon: IconName,
    icon_px: f32,
    is_close: bool,
    control_area: WindowControlArea,
}

fn render_win_btn(
    spec: WinBtnSpec,
    tokens: ThemeTokens,
    on_click: Option<WinBtnHandler>,
) -> impl IntoElement {
    let (hover_bg, hover_fg): (gpui_kit::Hsla, gpui_kit::Hsla) = if spec.is_close {
        (tokens.status_danger_solid, gpui_kit::rgb(0xFFFFFF).into())
    } else {
        (tokens.surface_item_hover, tokens.text_strong)
    };

    div()
        .id(spec.id)
        .group(spec.id)
        .w(px(30.0))
        .h(px(28.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(LayoutTokens::radius_xs())
        .cursor_pointer()
        .window_control_area(spec.control_area)
        .hover(move |s| s.bg(hover_bg))
        .when_some(on_click, |el, handler| {
            el.on_click(move |_, window, cx| {
                cx.stop_propagation();
                handler(window, cx);
            })
        })
        .child(
            gpui_kit::svg()
                .path(spec.icon.path())
                .size(px(spec.icon_px))
                .text_color(tokens.text_secondary)
                .group_hover(spec.id, move |s| s.text_color(hover_fg)),
        )
}
