//! 主页左侧 62% 纯净启动岛台（`hero-stage-card`）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, Window, div, px, relative,
};
use rust_i18n::t;
use silex_core::instance::InstanceRecord;

use crate::app::widgets::render_instance_avatar;
use crate::app::{AppState, NavRoute};
use crate::features::instances::core::{
    LaunchPhase, format_play_time_localized, loader_badge_label,
};
use crate::features::session::{focus_log_window_or_toast, start_launch};
use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};
use crate::ui::widgets::motion::{EntranceMotion, keyed_entrance};
use crate::ui::widgets::{StatusBadge, Tone};

/// 渲染左侧 62% 纯净启动舞台大卡。
pub(crate) fn render_hero_stage(window: &mut Window, cx: &mut App) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let versions_entity = crate::features::instances::InstanceStoreGlobal::entity(cx);
    let (active_id, launch_phase) = {
        let versions = versions_entity.read(cx);
        (
            versions.active_instance().map(|i| i.manifest.id.clone()),
            versions.launch_phase,
        )
    };

    let card = div()
        .flex_basis(relative(0.62))
        .flex_grow(1.6)
        .min_w_0()
        .min_h_0()
        .px(px(28.0))
        .py(px(26.0))
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .rounded(LayoutTokens::radius_hero())
        .shadow(tokens.shadow_card())
        .flex()
        .flex_col()
        .justify_between()
        .gap(px(20.0));

    let Some(active_id) = active_id else {
        return card
            .child(div().h(px(32.0)))
            .child(render_empty_hero_center(tokens))
            .child(render_empty_install_dock(tokens));
    };

    let (center_opacity, center_offset_y) = keyed_entrance(
        "home-hero-instance",
        active_id,
        EntranceMotion::new(8.0, 220),
        window,
        cx,
    );
    let (dock_opacity, dock_offset_y) = keyed_entrance(
        "home-hero-launch-phase",
        launch_phase,
        EntranceMotion::new(4.0, 180),
        window,
        cx,
    );

    let sys_memory = AppState::cached_system_memory(cx);
    let (top_bar, center_el) = {
        let versions = versions_entity.read(cx);
        let Some(inst) = versions.active_instance() else {
            return card
                .child(div().h(px(32.0)))
                .child(render_empty_hero_center(tokens))
                .child(render_empty_install_dock(tokens));
        };
        let mem_mb = AppState::resolve_effective_max_memory_mb(
            inst.manifest.overrides.max_memory_mb,
            &cx.global::<AppState>().config.launch,
            sys_memory,
        );
        (
            render_hero_top_bar(cx, inst),
            render_hero_center(cx, inst, mem_mb),
        )
    };

    card.child(top_bar)
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .opacity(center_opacity)
                .mt(center_offset_y)
                .child(center_el),
        )
        .child(
            div()
                .w_full()
                .opacity(dock_opacity)
                .mt(dock_offset_y)
                .child(render_launch_dock(cx, launch_phase)),
        )
}

/// 渲染无已安装实例时的空状态居中提示区。
fn render_empty_hero_center(tokens: ThemeTokens) -> impl IntoElement {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.0))
        .py(px(12.0))
        .child(
            div()
                .mb(px(4.0))
                .size(px(76.0))
                .rounded(px(10.0))
                .bg(tokens.surface_item)
                .border_1()
                .border_color(tokens.border_subtle)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::Box)
                        .size(px(34.0))
                        .text_color(tokens.text_muted),
                ),
        )
        .child(
            div()
                .text_size(px(28.0))
                .font_weight(FontWeight::BOLD)
                .text_color(tokens.text_strong)
                .child(t!("home.no_instance").to_string()),
        )
        .child(
            div()
                .text_size(px(13.0))
                .text_color(tokens.text_secondary)
                .child(t!("home.no_instance_desc").to_string()),
        )
}

/// 渲染无实例状态下的底部前往下载安装按钮区。
fn render_empty_install_dock(tokens: ThemeTokens) -> impl IntoElement {
    div()
        .w_full()
        .pt(px(8.0))
        .pb(px(18.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .child(
            div()
                .id("home-empty-install")
                .min_w(px(248.0))
                .h(px(50.0))
                .px(px(28.0))
                .rounded(px(10.0))
                .bg(tokens.accent)
                .border_1()
                .border_color(tokens.accent)
                .text_color(tokens.accent_fg)
                .text_size(px(16.0))
                .font_weight(FontWeight::BOLD)
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(9.0))
                .cursor_pointer()
                .hover(move |s| s.bg(tokens.accent_hover))
                .on_click(|_, _, cx| {
                    AppState::set_route(cx, NavRoute::Downloads);
                })
                .child(
                    Icon::new(IconName::Download)
                        .size(px(18.0))
                        .text_color(tokens.accent_fg),
                )
                .child(t!("home.install_new").to_string()),
        )
}

fn render_hero_top_bar(cx: &App, inst: &InstanceRecord) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let badge_label = loader_badge_label(&inst.manifest.loader)
        .unwrap_or_else(|| t!("home.isolated_badge").to_string());

    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(StatusBadge::new(badge_label).tone(Tone::Accent))
        .child(
            div()
                .id("home-instance-settings")
                .size(px(32.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(LayoutTokens::radius_sm())
                .border_1()
                .border_color(tokens.border_subtle)
                .bg(tokens.surface_item)
                .cursor_pointer()
                .hover(move |s| {
                    s.bg(tokens.surface_item_hover)
                        .border_color(tokens.border_strong)
                })
                .on_click(|_, _, cx| {
                    let inst_id = crate::features::instances::InstanceStoreGlobal::entity(cx)
                        .read(cx)
                        .active_instance()
                        .map(|i| i.manifest.id.clone());
                    if let Some(id) = inst_id {
                        crate::features::instances::core::actions::open_instance_detail(cx, id);
                        AppState::set_route(cx, NavRoute::Instances);
                    }
                })
                .child(
                    Icon::new(IconName::Settings)
                        .size(px(15.0))
                        .text_color(tokens.text_secondary),
                ),
        )
}

fn render_hero_center(cx: &App, inst: &InstanceRecord, mem_mb: u32) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mem_gb = mem_mb as f32 / 1024.0;
    let subtitle = match format_play_time_localized(inst.manifest.play_time_secs) {
        Some(play) => format!(
            "MC {} · {:.1} GB · {play}",
            inst.manifest.mc_version, mem_gb
        ),
        None => format!("MC {} · {:.1} GB", inst.manifest.mc_version, mem_gb),
    };

    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.0))
        .py(px(12.0))
        .child(
            div()
                .mb(px(4.0))
                .child(render_instance_avatar(inst, 76.0, 10.0)),
        )
        .child(
            div()
                .text_size(px(28.0))
                .font_weight(FontWeight::BOLD)
                .text_color(tokens.text_strong)
                .child(inst.manifest.name.clone()),
        )
        .child(
            div()
                .text_size(px(13.0))
                .text_color(tokens.text_secondary)
                .child(subtitle),
        )
}

fn render_launch_dock(cx: &App, phase: LaunchPhase) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let is_idle = phase == LaunchPhase::Idle;
    let is_running = phase == LaunchPhase::Running;

    let (bg, hover_bg, border, fg, icon, label) = if is_running {
        (
            tokens.status_success_bg,
            tokens.status_success_bg,
            tokens.status_success,
            tokens.status_success,
            IconName::Check,
            t!("home.running").to_string(),
        )
    } else if is_idle {
        (
            tokens.accent,
            tokens.accent_hover,
            tokens.accent,
            tokens.accent_fg,
            IconName::Play,
            t!("home.launch").to_string(),
        )
    } else {
        (
            tokens.accent_hover,
            tokens.accent_hover,
            tokens.accent,
            tokens.accent_fg,
            IconName::Play,
            t!("home.launching").to_string(),
        )
    };

    div()
        .w_full()
        .pt(px(8.0))
        .pb(px(18.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .child(
            div()
                .id("home-launch-btn")
                .min_w(px(248.0))
                .h(px(50.0))
                .px(px(28.0))
                .rounded(px(10.0))
                .bg(bg)
                .border_1()
                .border_color(border)
                .text_color(fg)
                .text_size(px(16.0))
                .font_weight(FontWeight::BOLD)
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(9.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_click(move |_, _, cx| {
                    if is_idle {
                        start_launch(cx);
                    } else {
                        focus_log_window_or_toast(cx);
                    }
                })
                .child(Icon::new(icon).size(px(18.0)).text_color(fg))
                .child(label),
        )
}
