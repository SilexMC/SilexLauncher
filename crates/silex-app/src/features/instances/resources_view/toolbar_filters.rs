//! 内容标签工具栏搜索框、分类筛选胶囊与弹出菜单项。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::Input;
use gpui_kit::{
    FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, px,
};
use rust_i18n::t;

use super::toolbar::ToolbarSnapshot;
use crate::features::instances::resources::ResourceFilterKind;
use crate::features::instances::{InstancesPage, ResourcesStoreGlobal};
use crate::ui::theme::{LayoutTokens, ThemeTokens};

pub(super) fn render_search_box(page: &InstancesPage, tokens: ThemeTokens) -> impl IntoElement {
    div()
        .w(px(236.0))
        .h(px(34.0))
        .px(px(11.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_input)
        .border_1()
        .border_color(tokens.border_card)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(
            Icon::new(IconName::Search)
                .size(px(14.0))
                .text_color(tokens.text_muted),
        )
        .child(
            div().flex_1().min_w_0().child(
                Input::new(&page.search.content)
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false),
            ),
        )
}

pub(super) fn render_filter_pills(snap: &ToolbarSnapshot, tokens: ThemeTokens) -> impl IntoElement {
    let filters = [
        (ResourceFilterKind::All, t!("versions.filter_all")),
        (ResourceFilterKind::Mod, t!("versions.filter_mods")),
        (
            ResourceFilterKind::ResourcePack,
            t!("versions.filter_resourcepacks"),
        ),
        (
            ResourceFilterKind::ShaderPack,
            t!("versions.filter_shaders"),
        ),
    ];

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .children(filters.into_iter().enumerate().map(|(idx, (kind, label))| {
            render_filter_pill(idx, kind, label.to_string(), snap.filter == kind, tokens)
        }))
}

fn render_filter_pill(
    idx: usize,
    kind: ResourceFilterKind,
    label: String,
    active: bool,
    tokens: ThemeTokens,
) -> impl IntoElement {
    div()
        .id(("inst-content-filter", idx))
        .h(px(32.0))
        .px(px(13.0))
        .rounded_full()
        .bg(if active {
            tokens.accent_soft
        } else {
            tokens.surface_item
        })
        .border_1()
        .border_color(if active {
            tokens.accent
        } else {
            tokens.border_subtle
        })
        .flex()
        .items_center()
        .text_size(px(12.5))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(if active {
            tokens.accent
        } else {
            tokens.text_secondary
        })
        .cursor_pointer()
        .hover(move |s| {
            if active {
                s
            } else {
                s.bg(tokens.surface_item_hover)
                    .text_color(tokens.text_primary)
            }
        })
        .on_click(move |_, _, cx| {
            let r = ResourcesStoreGlobal::entity(cx);
            r.update(cx, |s, cx| s.set_filter(kind, cx));
        })
        .child(label)
}

pub(super) struct MenuItemProps {
    pub(super) id: &'static str,
    pub(super) icon: IconName,
    pub(super) label: String,
    pub(super) active: bool,
    pub(super) disabled: bool,
}

pub(super) fn render_menu_item(
    props: MenuItemProps,
    tokens: ThemeTokens,
    on_click: impl Fn(&mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    let MenuItemProps {
        id,
        icon,
        label,
        active,
        disabled,
    } = props;
    let text_color = if disabled {
        tokens.text_muted
    } else if active {
        tokens.accent
    } else {
        tokens.text_primary
    };

    div()
        .id(id)
        .w_full()
        .h(px(32.0))
        .px(px(10.0))
        .rounded(LayoutTokens::radius_xs())
        .bg(if active {
            tokens.accent_soft
        } else {
            gpui_kit::transparent_black()
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .text_size(px(12.5))
        .text_color(text_color)
        .cursor_pointer()
        .hover(move |s| {
            if disabled {
                s
            } else {
                s.bg(tokens.surface_item_hover)
            }
        })
        .on_click(move |_, _, cx| {
            if !disabled {
                on_click(cx);
            }
        })
        .child(Icon::new(icon).size(px(14.0)).text_color(text_color))
        .child(label)
}
