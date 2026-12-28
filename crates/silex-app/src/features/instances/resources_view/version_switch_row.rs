//! 实例内容「切换版本」模态弹窗的单条可选版本行渲染。

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, px,
};
use rust_i18n::t;
use silex_content::modrinth::{ProjectVersion, VersionType};

use crate::ui::theme::{LayoutTokens, ThemeTokens};

pub(super) fn render_version_option(
    idx: usize,
    ver: &ProjectVersion,
    is_current: bool,
    is_selected: bool,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let ver_id = ver.id.clone();
    let filename = ver
        .files
        .iter()
        .find(|f| f.primary)
        .or_else(|| ver.files.first())
        .map(|f| f.filename.clone())
        .unwrap_or_default();
    let date_text = ver
        .date_published
        .as_deref()
        .map(format_published_date)
        .unwrap_or_default();
    let (badge_letter, badge_color, badge_bg) = match ver.version_type {
        VersionType::Release => ("R", tokens.accent, tokens.accent_soft),
        VersionType::Beta => ("B", tokens.status_warning, tokens.status_warning_bg),
        VersionType::Alpha => ("A", tokens.status_danger, tokens.status_danger_bg),
        VersionType::Unknown => ("?", tokens.text_muted, tokens.surface_card),
    };

    div()
        .id(("inst-ver-opt", idx))
        .w_full()
        .px(px(14.0))
        .py(px(11.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(if is_selected {
            tokens.accent_soft
        } else {
            tokens.surface_item
        })
        .border_1()
        .border_color(if is_selected {
            tokens.accent
        } else {
            tokens.border_subtle
        })
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .cursor_pointer()
        .hover(move |s| {
            if is_selected {
                s
            } else {
                s.border_color(tokens.border_strong)
            }
        })
        .on_click(move |_, _, cx| {
            let res = crate::features::instances::ResourcesStoreGlobal::entity(cx).clone();
            res.update(cx, |s, cx| s.select_switch_version(ver_id.clone(), cx));
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(
                    div()
                        .size(px(24.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(badge_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(badge_color)
                        .child(badge_letter),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.text_strong)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(ver.version_number.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(tokens.text_muted)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(filename),
                        ),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .items_end()
                .gap(px(3.0))
                .when(is_current, |col| {
                    col.child(
                        div()
                            .px(px(7.0))
                            .py(px(1.0))
                            .rounded_full()
                            .bg(tokens.surface_card)
                            .border_1()
                            .border_color(tokens.border_subtle)
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.text_secondary)
                            .child(t!("versions.switch_ver_current_badge").to_string()),
                    )
                })
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(tokens.text_muted)
                        .child(date_text),
                ),
        )
}

fn format_published_date(iso: &str) -> String {
    if iso.len() >= 10 {
        iso[..10].replace('-', "/")
    } else {
        iso.to_owned()
    }
}
