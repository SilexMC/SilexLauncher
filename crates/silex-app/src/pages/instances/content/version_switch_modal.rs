//! 实例内容「切换版本」居中模态弹窗（严格对照设计原型）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::{ProjectVersion, VersionType};

use crate::pages::instances::InstancesPage;
use crate::pages::instances::content::row::render_resource_icon;
use crate::state::AppState;
use crate::state::instances::resources::version_switch as switch_actions;
use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

/// 若「切换版本」弹窗处于打开状态，则在实例详情页顶层渲染全屏遮罩与居中模态窗。
pub(crate) fn render_version_switch_modal(cx: &mut Context<InstancesPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let (modal_opt, icon) = {
        let res = cx.global::<AppState>().resources.read(cx);
        let modal = res.version_switch.clone();
        let icon = modal
            .as_ref()
            .and_then(|m| res.icon_cache.get(&m.view.reference.blob_sha256).cloned());
        (modal, icon)
    };

    let Some(modal) = modal_opt else {
        return div().into_any_element();
    };

    let is_same_as_current = modal.selected_version_id.is_some()
        && modal.selected_version_id == modal.current_version_id;
    let can_confirm = !modal.loading
        && !modal.switching
        && modal.selected_version_id.is_some()
        && !is_same_as_current;

    let confirm_label = if modal.switching {
        t!("versions.switch_ver_switching").to_string()
    } else if is_same_as_current {
        t!("versions.switch_ver_current_installed").to_string()
    } else {
        t!("versions.switch_ver_confirm").to_string()
    };

    let kind = modal.view.reference.kind;
    let enabled = modal.view.reference.enabled;
    let subtitle = format!("{} · MC {}", modal.display_name, modal.mc_version);

    div()
        .id("inst-version-switch-scrim")
        .absolute()
        .inset_0()
        .bg(tokens.surface_scrim)
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            let res = cx.global::<AppState>().resources.clone();
            res.update(cx, |s, cx| s.close_version_switch(cx));
        })
        .child(
            div()
                .id("inst-version-switch-dialog")
                .w(px(460.0))
                .max_w(px(520.0))
                .rounded(LayoutTokens::radius_card())
                .bg(tokens.surface_modal)
                .border_1()
                .border_color(tokens.border_strong)
                .shadow(tokens.shadow_popover())
                .overflow_hidden()
                .flex()
                .flex_col()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .child(render_modal_header(icon, kind, enabled, subtitle, tokens))
                .child(render_modal_body(&modal, tokens))
                .child(render_modal_footer(
                    modal.switching,
                    can_confirm,
                    confirm_label,
                    tokens,
                )),
        )
        .into_any_element()
}

fn render_modal_header(
    icon: Option<crate::state::downloads::community::icons::CachedIcon>,
    kind: silex_content::store::ResourceKind,
    enabled: bool,
    subtitle: String,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .w_full()
        .px(px(18.0))
        .py(px(14.0))
        .border_b_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(render_resource_icon(icon, kind, enabled, tokens))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.text_strong)
                                .child(t!("versions.switch_ver_title").to_string()),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(tokens.text_muted)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(subtitle),
                        ),
                ),
        )
        .child(
            div()
                .id("inst-version-switch-close")
                .size(px(28.0))
                .rounded(LayoutTokens::radius_xs())
                .flex()
                .items_center()
                .justify_center()
                .text_color(tokens.text_muted)
                .cursor_pointer()
                .hover(move |s| {
                    s.bg(tokens.surface_item_hover)
                        .text_color(tokens.text_primary)
                })
                .on_click(|_, _, cx| {
                    let res = cx.global::<AppState>().resources.clone();
                    res.update(cx, |s, cx| s.close_version_switch(cx));
                })
                .child(Icon::new(IconName::Close).size(px(14.0))),
        )
}

fn render_modal_body(
    modal: &crate::state::instances::resources::VersionSwitchModalState,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let mut body = div()
        .id("inst-version-switch-list")
        .w_full()
        .max_h(px(320.0))
        .overflow_y_scroll()
        .px(px(16.0))
        .py(px(14.0))
        .flex()
        .flex_col()
        .gap(px(8.0));

    if modal.loading {
        body = body.child(
            div()
                .py(px(32.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.0))
                .text_color(tokens.text_muted)
                .child(t!("versions.switch_ver_loading").to_string()),
        );
    } else if let Some(err) = &modal.error {
        body = body.child(
            div()
                .py(px(24.0))
                .px(px(12.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_item)
                .text_size(px(12.5))
                .text_color(tokens.text_secondary)
                .child(err.clone()),
        );
    } else {
        body = body.children(modal.versions.iter().enumerate().map(|(idx, ver)| {
            let is_current = modal.current_version_id.as_deref() == Some(ver.id.as_str());
            let is_selected = modal.selected_version_id.as_deref() == Some(ver.id.as_str());
            render_version_option(idx, ver, is_current, is_selected, tokens)
        }));
    }

    body
}

fn render_version_option(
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
            let res = cx.global::<AppState>().resources.clone();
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

fn render_modal_footer(
    switching: bool,
    can_confirm: bool,
    confirm_label: String,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .w_full()
        .px(px(18.0))
        .py(px(12.0))
        .border_t_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .child(
            Button::new("inst-ver-switch-cancel")
                .disabled(switching)
                .label(t!("common.cancel").to_string())
                .on_click(|_, _, cx| {
                    let res = cx.global::<AppState>().resources.clone();
                    res.update(cx, |s, cx| s.close_version_switch(cx));
                }),
        )
        .child(
            Button::new("inst-ver-switch-confirm")
                .primary()
                .disabled(!can_confirm)
                .label(confirm_label)
                .on_click(|_, _, cx| {
                    switch_actions::apply_version_switch(cx);
                }),
        )
}

fn format_published_date(iso: &str) -> String {
    if iso.len() >= 10 {
        iso[..10].replace('-', "/")
    } else {
        iso.to_owned()
    }
}
