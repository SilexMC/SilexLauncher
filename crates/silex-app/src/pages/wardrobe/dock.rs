//! 3D 皮肤衣柜底部控制坞（左下角模型/披风/抗锯齿、居中双击改名、右下角应用/同步/复位/删除）。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::{Disableable as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_core::auth::AccountKind;
use silex_core::skin::SkinModelVariant;
use silex_skin::SkinVariant;

use super::{WardrobePage, account_bar};
use crate::ui::theme::{LayoutTokens, SilexTheme};
use crate::ui::widgets::motion;

impl WardrobePage {
    /// 判断当前选中的皮肤或模型变体是否与活跃账号已应用的皮肤存在差异。
    pub(super) fn has_unapplied_account_changes(&self, cx: &Context<Self>) -> bool {
        if !account_bar::can_apply_skin(cx) {
            return false;
        }
        let is_online = account_bar::can_remote_sync(cx);
        if is_online && (self.syncing_account || self.remote_upload_supported == Some(false)) {
            return false;
        }
        let Some(selected_id) = self.selected_id else {
            return false;
        };
        let current_variant = SkinModelVariant::from(self.viewport.read(cx).variant());
        match (self.account_applied_skin_id, self.account_applied_variant) {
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
        let tokens = SilexTheme::tokens(cx);
        let variant = self.viewport.read(cx).variant();
        let cape_enabled = self.viewport.read(cx).cape_enabled();
        let msaa_enabled = self.viewport.read(cx).msaa_enabled();
        let viewport_for_cape = self.viewport.clone();
        let viewport_for_aa = self.viewport.clone();
        let viewport_for_reset = self.viewport.clone();
        let selected_id = self.selected_id;
        let has_skin = selected_id.is_some();
        let is_classic = variant == SkinVariant::Classic && has_skin;
        let is_slim = variant == SkinVariant::Slim && has_skin;
        let active_skin = self.active_index().and_then(|i| self.skins.get(i));

        // 名称随切换轻微方向滑入
        let (_, name_offset) = if self.slide_epoch > 0 && self.slide_dir != 0 {
            motion::keyed_entrance(
                "wardrobe-name-slide",
                self.slide_epoch,
                0,
                18.0 * (self.slide_dir as f32),
                220,
                window,
                cx,
            )
        } else {
            (1.0_f32, px(0.0))
        };

        let is_microsoft = account_bar::active_account_summary(cx)
            .is_some_and(|acc| matches!(acc.kind, AccountKind::Microsoft));
        let has_remote_capes = is_microsoft && !self.remote_capes.is_empty();

        let mut cape_popover_buttons = Vec::new();
        if self.cape_popover_open && has_remote_capes {
            let none_selected = self.active_cape_id.is_none();
            cape_popover_buttons.push(
                Button::new("wardrobe-cape-none")
                    .xsmall()
                    .when(none_selected, |b| b.primary())
                    .when(!none_selected, |b| b.ghost())
                    .label(t!("wardrobe.cape_none").to_string())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cape_popover_open = false;
                        this.select_microsoft_cape(None, None, cx);
                    })),
            );
            for (idx, cape) in self.remote_capes.iter().enumerate() {
                let cape_id = cape.id.clone();
                let cape_url = cape.url.clone();
                let is_active = cape_id.is_some() && cape_id == self.active_cape_id;
                let label = if cape.alias.trim().is_empty() {
                    t!("wardrobe.cape_label").to_string()
                } else {
                    cape.alias.clone()
                };
                cape_popover_buttons.push(
                    Button::new(("wardrobe-remote-cape", idx))
                        .xsmall()
                        .when(is_active, |b| b.primary())
                        .when(!is_active, |b| b.ghost())
                        .label(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.cape_popover_open = false;
                            this.select_microsoft_cape(cape_id.clone(), Some(cape_url.clone()), cx);
                        })),
                );
            }
        }

        div()
            .w_full()
            .flex_shrink_0()
            .pt(px(6.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .when(!cape_popover_buttons.is_empty(), |col| {
                col.child(
                    div().w_full().flex().flex_row().justify_start().child(
                        div()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(LayoutTokens::radius_pill())
                            .bg(tokens.surface_card_elevated)
                            .border_1()
                            .border_color(tokens.border_card)
                            .shadow(tokens.shadow_popover())
                            .flex()
                            .flex_row()
                            .items_center()
                            .flex_wrap()
                            .gap(px(6.0))
                            .children(cape_popover_buttons),
                    ),
                )
            })
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    // 左下角：等权 flex_1 外层左对齐，确保中间皮肤名称严格几何居中
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_start()
                            .child({
                                div()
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
                                        Button::new("wardrobe-variant-classic")
                                            .xsmall()
                                            .disabled(!has_skin)
                                            .when(is_classic, |b| b.primary())
                                            .when(!is_classic, |b| b.ghost())
                                            .label(t!("wardrobe.variant_classic_short").to_string())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.set_active_variant(SkinVariant::Classic, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("wardrobe-variant-slim")
                                            .xsmall()
                                            .disabled(!has_skin)
                                            .when(is_slim, |b| b.primary())
                                            .when(!is_slim, |b| b.ghost())
                                            .label(t!("wardrobe.variant_slim_short").to_string())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.set_active_variant(SkinVariant::Slim, cx);
                                            })),
                                    )
                                    .child(
                                        div()
                                            .w(px(1.0))
                                            .h(px(14.0))
                                            .mx(px(2.0))
                                            .bg(tokens.border_subtle),
                                    )
                                    .child(if has_remote_capes {
                                        Button::new("wardrobe-toggle-cape")
                                            .xsmall()
                                            .when(cape_enabled || self.cape_popover_open, |b| {
                                                b.primary()
                                            })
                                            .when(!cape_enabled && !self.cape_popover_open, |b| {
                                                b.ghost()
                                            })
                                            .icon(if self.cape_popover_open {
                                                IconName::ChevronUp
                                            } else {
                                                IconName::ChevronDown
                                            })
                                            .label(t!("wardrobe.cape_label").to_string())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.cape_popover_open = !this.cape_popover_open;
                                                cx.notify();
                                            }))
                                    } else {
                                        Button::new("wardrobe-toggle-cape")
                                            .xsmall()
                                            .disabled(!has_skin)
                                            .when(cape_enabled && has_skin, |b| b.primary())
                                            .when(!cape_enabled || !has_skin, |b| b.ghost())
                                            .label(t!("wardrobe.cape_label").to_string())
                                            .on_click(move |_, _, cx| {
                                                viewport_for_cape.update(cx, |vp, cx| {
                                                    vp.set_cape_enabled(!cape_enabled, cx);
                                                });
                                            })
                                    })
                                    .child(
                                        div()
                                            .w(px(1.0))
                                            .h(px(14.0))
                                            .mx(px(2.0))
                                            .bg(tokens.border_subtle),
                                    )
                                    // 抗锯齿开关（4× RGSS MSAA 开 / 关）
                                    .child(
                                        Button::new("wardrobe-toggle-aa")
                                            .xsmall()
                                            .disabled(!has_skin)
                                            .when(msaa_enabled && has_skin, |b| b.primary())
                                            .when(!msaa_enabled || !has_skin, |b| b.ghost())
                                            .label(if msaa_enabled {
                                                t!("wardrobe.aa_on").to_string()
                                            } else {
                                                t!("wardrobe.aa_off").to_string()
                                            })
                                            .on_click(move |_, _, cx| {
                                                viewport_for_aa
                                                    .update(cx, |vp, cx| vp.toggle_msaa(cx));
                                            }),
                                    )
                            }),
                    )
                    // 底部几何居中：纯皮肤名（双击无边框极简下划线原地编辑）
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .when_some(active_skin, |row, skin| {
                                let skin_id = skin.id;
                                if self.renaming_skin_id == Some(skin_id) {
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
                                                Input::new(&self.rename_input)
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
                                                cx.listener(
                                                    move |this,
                                                          event: &MouseDownEvent,
                                                          window,
                                                          cx| {
                                                        if event.click_count >= 2 {
                                                            this.begin_rename(skin_id, window, cx);
                                                        }
                                                    },
                                                ),
                                            )
                                            .child(skin.name.clone()),
                                    )
                                }
                            }),
                    )
                    // 右下角：等权 flex_1 外层右对齐，确保与左下角胶囊对称且中间名称严格几何居中
                    .child({
                        let can_sync = account_bar::can_remote_sync(cx);
                        let show_apply = self.has_unapplied_account_changes(cx);
                        let syncing = self.syncing_account;
                        let uploading = self.uploading_skin;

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
                                bar.child(
                                    div()
                                        .w(px(1.0))
                                        .h(px(14.0))
                                        .mx(px(2.0))
                                        .bg(tokens.border_subtle),
                                )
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
                                .child(
                                    div()
                                        .w(px(1.0))
                                        .h(px(14.0))
                                        .mx(px(2.0))
                                        .bg(tokens.border_subtle),
                                )
                            })
                            .child(
                                Button::new("wardrobe-reset-view")
                                    .ghost()
                                    .xsmall()
                                    .disabled(!has_skin)
                                    .icon(IconName::RefreshCw)
                                    .label(t!("wardrobe.reset_view").to_string())
                                    .on_click(move |_, _, cx| {
                                        viewport_for_reset.update(cx, |vp, cx| vp.reset_view(cx));
                                    }),
                            )
                            .child(
                                div()
                                    .w(px(1.0))
                                    .h(px(14.0))
                                    .mx(px(2.0))
                                    .bg(tokens.border_subtle),
                            )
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
                    }),
            )
    }
}
