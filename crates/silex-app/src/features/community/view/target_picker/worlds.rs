//! 安装目标选择器共享筹码与存档行渲染辅助函数。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, Window, div, px,
};
use rust_i18n::t;

use crate::features::community::view::CommunityView;
use crate::features::instances::core::worlds as worlds_actions;
use crate::ui::theme::{LayoutTokens, ThemeTokens};
use crate::ui::widgets::{InlineHint, Tone};

/// 渲染整合包目标新实例名输入区块。
pub(super) fn render_modpack_target_embedded(
    page: &CommunityView,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.text_strong)
                .child(t!("downloads.modpack_instance_name").to_string()),
        )
        .child(Input::new(&page.modpack_name_input))
        .child(InlineHint::new(
            Tone::Info,
            t!("downloads.modpack_install_hint").to_string(),
        ))
}

/// 渲染数据包目标世界存档选择区块。
pub(super) fn render_world_row(
    inst_id: String,
    worlds: Vec<(String, String)>,
    selected_world: Option<&str>,
    loading: bool,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let inst_for_refresh = inst_id;
    let mut section = div().w_full().flex().flex_col().gap(px(8.0)).child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.text_secondary)
                    .child(t!("downloads.target_world_title").to_string()),
            )
            .child(
                Button::new("mr-refresh-worlds-btn")
                    .icon(IconName::RefreshCw)
                    .label(t!("common.refresh").to_string())
                    .on_click(move |_, _, cx| {
                        worlds_actions::refresh_instance_worlds(cx, inst_for_refresh.clone());
                    }),
            ),
    );

    if loading {
        section = section.child(
            div()
                .text_size(px(12.0))
                .text_color(tokens.text_muted)
                .child(t!("common.loading").to_string()),
        );
    } else if worlds.is_empty() {
        section = section.child(InlineHint::new(
            Tone::Warning,
            t!("downloads.target_no_worlds").to_string(),
        ));
    } else {
        section = section.child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(8.0))
                .children(
                    worlds
                        .into_iter()
                        .enumerate()
                        .map(|(idx, (folder, level_name))| {
                            let active = selected_world == Some(folder.as_str());
                            let label = if level_name.trim().is_empty() {
                                folder.clone()
                            } else {
                                level_name
                            };
                            render_target_chip(
                                ("mr-target-world", idx),
                                label,
                                active,
                                tokens,
                                move |_, _, cx| {
                                    let mr =
                                        crate::features::community::CommunityStoreGlobal::entity(
                                            cx,
                                        );
                                    mr.update(cx, |s, cx| {
                                        s.set_target_world(Some(folder.clone()), cx);
                                    });
                                },
                            )
                        }),
                ),
        );
    }
    section
}

/// 渲染单个可点击的目标选择筹码按钮。
pub(super) fn render_target_chip(
    id: (&'static str, usize),
    label: String,
    active: bool,
    tokens: ThemeTokens,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(11.0))
        .py(px(5.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(if active {
            tokens.accent_soft
        } else {
            tokens.surface_item
        })
        .border_1()
        .border_color(if active {
            tokens.accent.opacity(0.55)
        } else {
            tokens.border_subtle
        })
        .text_size(px(12.5))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            tokens.accent
        } else {
            tokens.text_primary
        })
        .cursor_pointer()
        .hover(move |s| {
            s.bg(if active {
                tokens.accent_soft
            } else {
                tokens.surface_item_hover
            })
            .border_color(tokens.accent.opacity(0.45))
        })
        .on_click(on_click)
        .child(label)
}
