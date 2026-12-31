//! 3D 皮肤衣柜底部控制坞各子胶囊组件（左侧外观/抗锯齿、居中名称、右侧操作）。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Pixels, StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::skin::SavedSkin;

use super::WardrobePage;
use super::dock;
use crate::ui::skin_viewport::SkinViewport;
use crate::ui::theme::{LayoutTokens, SilexTheme};

/// 渲染左下角胶囊（外观工作台开关 + 4x MSAA 抗锯齿开关）。
pub(super) fn render_left_controls(
    page: &WardrobePage,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let msaa_enabled = page.viewport.read(cx).msaa_enabled();
    let has_skin = page.library.selected_id.is_some();
    let appearance_active = (page.armor.panel_open || page.armor.has_any_equipped()) && has_skin;

    let capsule = div()
        .px(px(10.0))
        .py(px(5.0))
        .rounded(LayoutTokens::radius_pill())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            Button::new("wardrobe-toggle-appearance")
                .xsmall()
                .disabled(!has_skin)
                .when(appearance_active, ButtonVariants::primary)
                .when(!appearance_active, ButtonVariants::ghost)
                .icon(IconName::Sparkles)
                .label(t!("wardrobe.appearance_label").to_string())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_armor_panel(window, cx);
                })),
        )
        .child(render_divider(tokens.border_subtle))
        .child(
            Button::new("wardrobe-toggle-aa")
                .xsmall()
                .disabled(!has_skin)
                .when(msaa_enabled && has_skin, ButtonVariants::primary)
                .when(!msaa_enabled || !has_skin, ButtonVariants::ghost)
                .label(if msaa_enabled {
                    t!("wardrobe.aa_on").to_string()
                } else {
                    t!("wardrobe.aa_off").to_string()
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.viewport.update(cx, SkinViewport::toggle_msaa);
                })),
        );

    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .justify_start()
        .child(capsule)
        .into_any_element()
}

/// 渲染底部居中纯皮肤名称（双击原地编辑）。
pub(super) fn render_center_name(
    page: &WardrobePage,
    active_skin: Option<&SavedSkin>,
    name_offset: Pixels,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);

    div()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .when_some(active_skin, |row, skin| {
            let skin_id = skin.id;
            if page.rename.target_skin_id == Some(skin_id) {
                row.child(
                    div()
                        .w(px(210.0))
                        .px(px(6.0))
                        .pb(px(2.0))
                        .border_b_2()
                        .border_color(tokens.accent)
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .child(
                            Input::new(&page.rename.input)
                                .appearance(false)
                                .bordered(false)
                                .focus_bordered(false),
                        ),
                )
            } else {
                row.child(
                    div()
                        .id("wardrobe-skin-name-display")
                        .ml(name_offset)
                        .px(px(10.0))
                        .py(px(4.0))
                        .rounded(LayoutTokens::radius_sm())
                        .max_w(px(300.0))
                        .truncate()
                        .cursor_text()
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .hover(move |s| s.bg(tokens.surface_item_hover))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                if event.click_count >= 2 {
                                    this.begin_rename(skin_id, window, cx);
                                }
                            }),
                        )
                        .child(skin.name.clone()),
                )
            }
        })
        .into_any_element()
}

/// 渲染右下角胶囊（应用到账号、远端同步、复位视角、删除）。
pub(super) fn render_right_controls(
    page: &WardrobePage,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let selected_id = page.library.selected_id;
    let has_skin = selected_id.is_some();
    let can_sync = dock::can_remote_sync(cx);
    let show_apply = page.has_unapplied_account_changes(cx);
    let syncing = page.account_sync.syncing;
    let uploading = page.account_sync.uploading;

    let right_capsule = div()
        .px(px(10.0))
        .py(px(5.0))
        .rounded(LayoutTokens::radius_pill())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .when(show_apply, |bar| {
            bar.child(
                Button::new("wardrobe-apply-account")
                    .primary()
                    .xsmall()
                    .icon(if can_sync {
                        IconName::Upload
                    } else {
                        IconName::Check
                    })
                    .disabled(uploading || syncing)
                    .label(if uploading {
                        t!("wardrobe.applying_skin").to_string()
                    } else {
                        t!("wardrobe.apply_short").to_string()
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.apply_selected_skin_to_account(cx);
                    })),
            )
        })
        .when(show_apply && !can_sync, |bar| {
            bar.child(render_divider(tokens.border_subtle))
        })
        .when(can_sync, |bar| {
            bar.child(
                Button::new("wardrobe-sync-account")
                    .ghost()
                    .xsmall()
                    .icon(IconName::RefreshCw)
                    .disabled(syncing || uploading)
                    .label(if syncing {
                        t!("wardrobe.syncing_account").to_string()
                    } else {
                        t!("wardrobe.sync_short").to_string()
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sync_active_account(true, cx);
                    })),
            )
            .child(render_divider(tokens.border_subtle))
        })
        .child(
            Button::new("wardrobe-reset-view")
                .ghost()
                .xsmall()
                .disabled(!has_skin)
                .icon(IconName::RefreshCw)
                .label(t!("wardrobe.reset_view").to_string())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.viewport.update(cx, SkinViewport::reset_view);
                })),
        )
        .child(render_divider(tokens.border_subtle))
        .child(
            div()
                .id("wardrobe-dock-delete")
                .w(px(26.0))
                .h(px(26.0))
                .rounded(LayoutTokens::radius_pill())
                .flex()
                .items_center()
                .justify_center()
                .when(has_skin, |el| {
                    el.cursor_pointer()
                        .hover(move |s| s.bg(tokens.status_danger_bg))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(id) = selected_id {
                                this.delete_skin(id, cx);
                            }
                        }))
                })
                .when(!has_skin, |el| el.opacity(0.35))
                .child(
                    Icon::new(IconName::Trash)
                        .size(px(14.0))
                        .text_color(tokens.status_danger),
                ),
        );

    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .child(right_capsule)
        .into_any_element()
}

fn render_divider(color: gpui_kit::Hsla) -> AnyElement {
    div()
        .w(px(1.0))
        .h(px(14.0))
        .mx(px(2.0))
        .bg(color)
        .into_any_element()
}
