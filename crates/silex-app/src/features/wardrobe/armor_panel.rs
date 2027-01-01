//! 3D 皮肤衣柜左侧统一「外观」工作台 UI（窄版现代滑入聚焦面板：模型变体、披风、盔甲与纹饰）。

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{Spring, spring};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_core::auth::AccountKind;
use silex_core::skin::ArmorCatalog;
use silex_skin::SkinVariant;

use super::WardrobePage;
use super::armor::{ArmorCatalogLoadState, ArmorPanelTab};
use super::armor_grid::{render_material_section, render_slot_tabs};
use super::armor_trim_grid::{render_trim_material_section, render_trim_pattern_section};
use super::dock::active_account_summary;
use crate::ui::theme::{LayoutTokens, SilexTheme};
use crate::ui::widgets::motion::{self, EntranceMotion, mount_entrance};

/// 披风控制模式（决定顶栏「披风」按钮的交互行为）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CapeControlMode {
    /// 非正版或无远端披风：仅切换本地 3D 视口披风预览。
    LocalToggle,
    /// 正版单披风：单击直接佩戴或隐藏该唯一披风。
    MicrosoftSingle,
    /// 正版多披风（不少于 2 件）：单击展开或收起披风下拉浮层。
    MicrosoftDropdown,
}

fn resolve_cape_control_mode(page: &WardrobePage, cx: &Context<WardrobePage>) -> CapeControlMode {
    let is_microsoft =
        active_account_summary(cx).is_some_and(|acc| matches!(acc.kind, AccountKind::Microsoft));
    if !is_microsoft {
        return CapeControlMode::LocalToggle;
    }
    match page.account_sync.remote_capes.len() {
        0 => CapeControlMode::LocalToggle,
        1 => CapeControlMode::MicrosoftSingle,
        _ => CapeControlMode::MicrosoftDropdown,
    }
}

/// 渲染左侧绝对定位的窄版统一「外观」工作台（随 `focus_t` 平滑滑入与淡入）。
pub(super) fn render_armor_workbench_panel(
    page: &WardrobePage,
    panel_w: f32,
    focus_t: f32,
    window: &mut Window,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let left_offset = 20.0 - 44.0 * (1.0 - focus_t);
    let opacity = ((focus_t - 0.08) / 0.92).clamp(0.0, 1.0);
    let inner_w = (panel_w - 26.0).max(200.0);

    let armor_section: AnyElement = match &page.armor.catalog_state {
        ArmorCatalogLoadState::Idle | ArmorCatalogLoadState::Loading => {
            render_armor_loading_block(cx)
        }
        ArmorCatalogLoadState::Unavailable => render_armor_unavailable_block(cx),
        ArmorCatalogLoadState::Ready(catalog) => {
            render_armor_ready_block(page, catalog, inner_w, window, cx)
        }
    };

    let cape_mode = resolve_cape_control_mode(page, cx);
    let show_cape_popover =
        page.armor.cape_menu_open && cape_mode == CapeControlMode::MicrosoftDropdown;

    div()
        .id("wardrobe-armor-workbench")
        .absolute()
        .left(px(left_offset))
        .top(px(16.0))
        .bottom(px(16.0))
        .w(px(panel_w))
        .opacity(opacity)
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card_elevated)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_popover())
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.close_cape_menu(cx);
            }),
        )
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .id("wardrobe-armor-panel-body")
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .px(px(12.0))
                .py(px(12.0))
                .flex()
                .flex_col()
                .gap(px(9.0))
                .child(render_basic_appearance_bar(page, cape_mode, cx))
                .child(armor_section),
        )
        .when(show_cape_popover, |panel| {
            panel.child(render_cape_popover_overlay(page, window, cx))
        })
        .into_any_element()
}

/// 渲染紧凑单行基础外观条（左侧 `Classic / Slim` 分段胶囊 + 右侧统一「披风」与「重置」操作）。
fn render_basic_appearance_bar(
    page: &WardrobePage,
    cape_mode: CapeControlMode,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let variant = page.viewport.read(cx).variant();
    let cape_enabled = page.viewport.read(cx).cape_enabled();
    let has_skin = page.library.selected_id.is_some();
    let is_classic = variant == SkinVariant::Classic && has_skin;
    let is_slim = variant == SkinVariant::Slim && has_skin;
    let cape_updating = page.account_sync.cape_task.is_some() || page.account_sync.syncing;
    let can_reset =
        page.armor.has_any_equipped() || cape_enabled || page.account_sync.active_cape_id.is_some();
    let reset_disabled =
        !has_skin || !can_reset || (cape_updating && !page.armor.has_any_equipped());

    let model_segmented = div()
        .p(px(2.0))
        .rounded(LayoutTokens::radius_pill())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .child(
            Button::new("wardrobe-variant-classic")
                .xsmall()
                .disabled(!has_skin)
                .when(is_classic, ButtonVariants::primary)
                .when(!is_classic, ButtonVariants::ghost)
                .label(t!("wardrobe.variant_classic_short").to_string())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_active_variant(SkinVariant::Classic, cx);
                })),
        )
        .child(
            Button::new("wardrobe-variant-slim")
                .xsmall()
                .disabled(!has_skin)
                .when(is_slim, ButtonVariants::primary)
                .when(!is_slim, ButtonVariants::ghost)
                .label(t!("wardrobe.variant_slim_short").to_string())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_active_variant(SkinVariant::Slim, cx);
                })),
        );

    let cape_control =
        render_cape_trigger(page, cape_mode, has_skin, cape_enabled, cape_updating, cx);

    let right_actions = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .child(cape_control)
        .child(
            Button::new("wardrobe-appearance-reset")
                .xsmall()
                .ghost()
                .disabled(reset_disabled)
                .label(t!("wardrobe.appearance_reset").to_string())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.reset_all_appearance(cx);
                })),
        );

    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .child(model_segmented)
        .child(right_actions)
        .into_any_element()
}

/// 渲染顶栏右侧统一的「披风」触发控件（本地预览开关、正版单披风直切、正版多披风下拉触发）。
fn render_cape_trigger(
    page: &WardrobePage,
    cape_mode: CapeControlMode,
    has_skin: bool,
    cape_enabled: bool,
    cape_updating: bool,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let label = t!("wardrobe.cape_label").to_string();

    match cape_mode {
        CapeControlMode::LocalToggle => Button::new("wardrobe-toggle-cape")
            .xsmall()
            .disabled(!has_skin)
            .when(cape_enabled && has_skin, ButtonVariants::primary)
            .when(!cape_enabled || !has_skin, ButtonVariants::ghost)
            .label(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.viewport.update(cx, |vp, cx| {
                    vp.set_cape_enabled(!cape_enabled, cx);
                });
            }))
            .into_any_element(),
        CapeControlMode::MicrosoftSingle => {
            let is_equipped = page.account_sync.active_cape_id.is_some();
            Button::new("wardrobe-toggle-cape")
                .xsmall()
                .disabled(!has_skin || cape_updating)
                .when(is_equipped && has_skin, ButtonVariants::primary)
                .when(!is_equipped || !has_skin, ButtonVariants::ghost)
                .label(label)
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.account_sync.active_cape_id.is_some() {
                        this.select_microsoft_cape(None, None, cx);
                    } else if let Some(only) = this.account_sync.remote_capes.first() {
                        let cape_id = only.id.clone();
                        let cape_url = only.url.clone();
                        this.select_microsoft_cape(cape_id, Some(cape_url), cx);
                    }
                }))
                .into_any_element()
        }
        CapeControlMode::MicrosoftDropdown => {
            let is_equipped = page.account_sync.active_cape_id.is_some() && has_skin;
            let menu_open = page.armor.cape_menu_open;
            let disabled = !has_skin || cape_updating;
            let chevron = if menu_open {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            };

            let (bg, hover_bg, fg, chevron_fg) = if is_equipped {
                (
                    tokens.accent,
                    tokens.accent_hover,
                    tokens.accent_fg,
                    tokens.accent_fg,
                )
            } else if menu_open {
                (
                    tokens.surface_item_hover,
                    tokens.surface_item_hover,
                    tokens.text_strong,
                    tokens.text_primary,
                )
            } else {
                (
                    tokens.surface_card.opacity(0.0),
                    tokens.surface_item_hover,
                    tokens.text_primary,
                    tokens.text_muted,
                )
            };

            let mut trigger = div()
                .id("wardrobe-toggle-cape")
                .h(px(22.0))
                .px(px(8.0))
                .rounded(LayoutTokens::radius_pill())
                .bg(bg)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(3.0))
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .child(label)
                .child(Icon::new(chevron).size(px(11.0)).text_color(chevron_fg));

            if disabled {
                trigger = trigger.opacity(0.45);
            } else {
                trigger = trigger
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_cape_menu(cx);
                    }));
            }

            trigger.into_any_element()
        }
    }
}

/// 渲染正版多披风下拉浮层（带下半区点击遮罩与柔和勾选列表）。
fn render_cape_popover_overlay(
    page: &WardrobePage,
    window: &mut Window,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let cape_updating = page.account_sync.cape_task.is_some() || page.account_sync.syncing;
    let none_selected = page.account_sync.active_cape_id.is_none();
    let (pop_opacity, pop_offset_y) =
        mount_entrance("wardrobe-cape-popover-enter", -6.0, 160, window, cx);

    let mut cape_items = Vec::with_capacity(page.account_sync.remote_capes.len());
    for (idx, cape) in page.account_sync.remote_capes.iter().enumerate() {
        let is_active =
            cape.id.is_some() && cape.id.as_deref() == page.account_sync.active_cape_id.as_deref();
        let label = if cape.alias.trim().is_empty() {
            t!("wardrobe.cape_label").to_string()
        } else {
            cape.alias.clone()
        };
        cape_items.push(render_cape_menu_item(
            ("wardrobe-cape-option", idx),
            label,
            is_active,
            cape_updating,
            cx.listener(move |this, _, _, cx| {
                if let Some(selected) = this.account_sync.remote_capes.get(idx) {
                    let cape_id = selected.id.clone();
                    let cape_url = selected.url.clone();
                    this.select_microsoft_cape(cape_id, Some(cape_url), cx);
                }
            }),
            cx,
        ));
    }

    div()
        .id("wardrobe-cape-popover-backdrop")
        .absolute()
        .top(px(44.0))
        .left_0()
        .right_0()
        .bottom_0()
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.close_cape_menu(cx);
            }),
        )
        .on_click(cx.listener(|this, _, _, cx| {
            cx.stop_propagation();
            this.close_cape_menu(cx);
        }))
        .child(
            div()
                .id("wardrobe-cape-popover-card")
                .absolute()
                .top(px(2.0) + pop_offset_y)
                .right(px(12.0))
                .w(px(176.0))
                .max_h(px(224.0))
                .p(px(5.0))
                .opacity(pop_opacity)
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_modal)
                .border_1()
                .border_color(tokens.border_strong)
                .shadow(tokens.shadow_popover())
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(render_cape_menu_item(
                    "wardrobe-cape-option-none",
                    t!("wardrobe.cape_none").to_string(),
                    none_selected,
                    cape_updating,
                    cx.listener(|this, _, _, cx| {
                        this.select_microsoft_cape(None, None, cx);
                    }),
                    cx,
                ))
                .child(
                    div()
                        .w_full()
                        .h(px(1.0))
                        .my(px(2.0))
                        .bg(tokens.border_subtle),
                )
                .children(cape_items),
        )
        .into_any_element()
}

/// 渲染披风下拉菜单中的单个选项行（柔和选中态 + 右侧勾选图标）。
fn render_cape_menu_item(
    id: impl Into<gpui_kit::ElementId>,
    label: String,
    selected: bool,
    disabled: bool,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
    cx: &Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let mut row = div()
        .id(id)
        .w_full()
        .px(px(8.0))
        .py(px(6.0))
        .rounded(LayoutTokens::radius_xs())
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .when(selected, |el| el.bg(tokens.accent_soft))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.0))
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if selected {
                    tokens.text_strong
                } else {
                    tokens.text_primary
                })
                .child(label),
        )
        .when(selected, |el| {
            el.child(
                Icon::new(IconName::Check)
                    .size(px(12.0))
                    .text_color(tokens.accent),
            )
        });

    if disabled {
        row = row.opacity(0.45);
    } else {
        row = row
            .cursor_pointer()
            .when(!selected, |el| {
                el.hover(move |s| s.bg(tokens.surface_item_hover))
            })
            .on_click(on_click);
    }

    row.into_any_element()
}

/// 渲染盔甲与纹饰区块加载中提示。
fn render_armor_loading_block(cx: &Context<WardrobePage>) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    div()
        .w_full()
        .py(px(28.0))
        .px(px(14.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.0))
        .child(
            Icon::new(IconName::RefreshCw)
                .size(px(18.0))
                .text_color(tokens.text_muted),
        )
        .child(
            div()
                .text_center()
                .text_size(px(12.0))
                .text_color(tokens.text_secondary)
                .child(t!("wardrobe.armor_loading").to_string()),
        )
        .into_any_element()
}

/// 渲染本地未检测到 1.20+ `.jar` 时的引导空态（不影响上方模型与披风切换）。
fn render_armor_unavailable_block(cx: &mut Context<WardrobePage>) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    div()
        .w_full()
        .py(px(24.0))
        .px(px(14.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.0))
        .child(
            div()
                .w(px(36.0))
                .h(px(36.0))
                .rounded(LayoutTokens::radius_pill())
                .bg(tokens.accent_soft)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::Sparkles)
                        .size(px(16.0))
                        .text_color(tokens.accent),
                ),
        )
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.text_strong)
                .child(t!("wardrobe.armor_unavailable_title").to_string()),
        )
        .child(
            div()
                .max_w(px(230.0))
                .text_center()
                .text_size(px(11.5))
                .text_color(tokens.text_secondary)
                .child(t!("wardrobe.armor_unavailable_desc").to_string()),
        )
        .child(
            Button::new("wardrobe-armor-rescan")
                .primary()
                .small()
                .icon(IconName::RefreshCw)
                .label(t!("wardrobe.armor_rescan").to_string())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ensure_armor_catalog_loaded(true, cx);
                })),
        )
        .into_any_element()
}

/// 渲染就绪态盔甲与纹饰核心编辑区（4 槽位动态光带栏 + 弹簧滑块 `材质 / 纹饰` 分段切换）。
fn render_armor_ready_block(
    page: &WardrobePage,
    catalog: &Arc<ArmorCatalog>,
    inner_w: f32,
    window: &mut Window,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    let active_sel = page.armor.active_selection();
    let active_mat = active_sel
        .material_id
        .as_deref()
        .and_then(|id| catalog.materials.iter().find(|m| m.id == id));
    let active_tab = page.armor.active_tab;
    let has_trim_pattern = active_sel.trim_pattern_id.is_some();

    // 分段 Tab 背景滑块物理弹簧（0.0 = 材质，1.0 = 纹饰）
    let tab_target = match active_tab {
        ArmorPanelTab::Material => 0.0_f32,
        ArmorPanelTab::Trim => 1.0_f32,
    };
    let tab_t = spring(
        "wardrobe-armor-tab-slider",
        tab_target,
        Spring::new(Duration::from_millis(260)).with_damping(0.76),
        window,
        cx,
    )
    .clamp(0.0, 1.0);
    let pill_w = ((inner_w - 8.0) * 0.5).max(80.0);
    let pill_left = 3.0 + tab_t * (pill_w + 2.0);

    let tab_switcher = div()
        .relative()
        .w_full()
        .p(px(3.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .child(
            div()
                .absolute()
                .top(px(3.0))
                .bottom(px(3.0))
                .left(px(pill_left))
                .w(px(pill_w))
                .rounded(LayoutTokens::radius_xs())
                .bg(tokens.surface_card_elevated)
                .border_1()
                .border_color(tokens.border_strong),
        )
        .child(render_tab_button(
            "wardrobe-armor-tab-material",
            t!("wardrobe.armor_tab_material").to_string(),
            active_tab == ArmorPanelTab::Material,
            ArmorPanelTab::Material,
            cx,
        ))
        .child(render_tab_button(
            "wardrobe-armor-tab-trim",
            t!("wardrobe.armor_tab_trim").to_string(),
            active_tab == ArmorPanelTab::Trim,
            ArmorPanelTab::Trim,
            cx,
        ));

    let tab_body: AnyElement = match active_tab {
        ArmorPanelTab::Material => {
            render_material_section(page, catalog, active_mat, inner_w, window, cx)
        }
        ArmorPanelTab::Trim => {
            if active_mat.is_none() {
                let (hint_opacity, hint_y) = motion::keyed_entrance(
                    "wardrobe-trim-empty-hint",
                    page.armor.content_epoch,
                    EntranceMotion::new(10.0, 240),
                    window,
                    cx,
                );
                div()
                    .w_full()
                    .mt(hint_y)
                    .opacity(hint_opacity)
                    .py(px(22.0))
                    .px(px(12.0))
                    .rounded(LayoutTokens::radius_sm())
                    .bg(tokens.surface_card)
                    .border_1()
                    .border_color(tokens.border_subtle)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(tokens.text_muted)
                            .child(t!("wardrobe.armor_trim_need_armor").to_string()),
                    )
                    .into_any_element()
            } else {
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(render_trim_pattern_section(
                        page, catalog, inner_w, window, cx,
                    ))
                    .when(has_trim_pattern, |col| {
                        col.child(render_trim_material_section(
                            page, catalog, inner_w, window, cx,
                        ))
                    })
                    .into_any_element()
            }
        }
    };

    div()
        .w_full()
        .pt(px(8.0))
        .border_t_1()
        .border_color(tokens.border_subtle)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(render_slot_tabs(page, catalog, inner_w, window, cx))
        .child(tab_switcher)
        .child(tab_body)
        .into_any_element()
}

/// 渲染单个分段切换 Tab 按钮（透明前景层，底层由弹簧滑块承托高亮）。
fn render_tab_button(
    id: &'static str,
    label: String,
    active: bool,
    tab: ArmorPanelTab,
    cx: &mut Context<WardrobePage>,
) -> AnyElement {
    let tokens = SilexTheme::tokens(cx);
    div()
        .id(id)
        .relative()
        .flex_1()
        .py(px(4.0))
        .rounded(LayoutTokens::radius_xs())
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.5))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(if active {
            tokens.text_strong
        } else {
            tokens.text_muted
        })
        .hover(move |s| {
            if active {
                s
            } else {
                s.text_color(tokens.text_primary)
            }
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.select_armor_tab(tab, cx);
        }))
        .child(label)
        .into_any_element()
}
