//! 实例详情页壳层（顶部实例概览头、四标签分段切换栏与导出页签）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::Button;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::instance::InstanceRecord;

use crate::components::{
    InlineHint, PixelBlock, PixelBlockKind, SectionCard, StatusBadge, SubTabBar, SubTabItem, Tone,
};
use crate::pages::versions::{VersionsPage, content, settings_tab, worlds_tab};
use crate::state::launch as launch_actions;
use crate::state::resources::actions as res_actions;
use crate::state::worlds::actions as world_actions;
use crate::state::{
    AppState, InstanceDetailTab, NavRoute, format_play_time_localized, loader_badge_label,
};
use crate::theme::{LayoutTokens, SilexTheme};

/// 渲染单个实例的详情页（顶部概览 + 四标签切换 + 当前标签主体）。
pub(crate) fn render_instance_detail(
    page: &VersionsPage,
    inst: &InstanceRecord,
    cx: &mut Context<VersionsPage>,
) -> impl IntoElement {
    let tab = cx.global::<AppState>().versions.read(cx).detail_tab;
    let content_inst_id = inst.manifest.id.clone();
    let worlds_inst_id = inst.manifest.id.clone();

    let tabs = SubTabBar::new(vec![
        SubTabItem::new("inst-tab-content", t!("versions.tab_content").to_string())
            .icon(IconName::Boxes)
            .active(tab == InstanceDetailTab::Content)
            .on_click(move |_, _, cx| {
                let v = cx.global::<AppState>().versions.clone();
                v.update(cx, |s, cx| s.set_detail_tab(InstanceDetailTab::Content, cx));
                res_actions::sync_and_load_instance(cx, content_inst_id.clone());
            }),
        SubTabItem::new("inst-tab-worlds", t!("versions.tab_worlds").to_string())
            .icon(IconName::Globe)
            .active(tab == InstanceDetailTab::Worlds)
            .on_click(move |_, _, cx| {
                let v = cx.global::<AppState>().versions.clone();
                v.update(cx, |s, cx| s.set_detail_tab(InstanceDetailTab::Worlds, cx));
                world_actions::refresh_instance_worlds(cx, worlds_inst_id.clone());
            }),
        SubTabItem::new("inst-tab-settings", t!("versions.tab_settings").to_string())
            .icon(IconName::Settings)
            .active(tab == InstanceDetailTab::Settings)
            .on_click(|_, _, cx| {
                let v = cx.global::<AppState>().versions.clone();
                v.update(cx, |s, cx| {
                    s.set_detail_tab(InstanceDetailTab::Settings, cx);
                });
            }),
        SubTabItem::new("inst-tab-export", t!("versions.tab_export").to_string())
            .icon(IconName::Upload)
            .active(tab == InstanceDetailTab::Export)
            .on_click(|_, _, cx| {
                let v = cx.global::<AppState>().versions.clone();
                v.update(cx, |s, cx| s.set_detail_tab(InstanceDetailTab::Export, cx));
            }),
    ])
    .pill_track();

    let body = match tab {
        InstanceDetailTab::Content => {
            content::render_content_tab(page, inst, cx).into_any_element()
        }
        InstanceDetailTab::Worlds => worlds_tab::render_worlds_tab(inst, cx).into_any_element(),
        InstanceDetailTab::Settings => {
            settings_tab::render_settings_tab(page, inst, cx).into_any_element()
        }
        InstanceDetailTab::Export => render_export_tab(inst, cx).into_any_element(),
    };

    div()
        .id("versions-detail-page")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .p(px(LayoutTokens::PAGE_PADDING))
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(render_detail_hero(inst, cx))
        .child(tabs)
        .child(body)
}

fn render_detail_hero(inst: &InstanceRecord, cx: &mut Context<VersionsPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let game_dir = inst.instance_dir.clone();
    let launch_id = inst.manifest.id.clone();

    div()
        .w_full()
        .p(px(16.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_card())
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(14.0))
        .child(render_detail_hero_identity(inst, tokens))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    Button::new("inst-detail-open-dir")
                        .icon(IconName::FolderOpen)
                        .label(t!("versions.open_game_dir").to_string())
                        .on_click(move |_, _, _| AppState::open_folder(&game_dir)),
                )
                .child(
                    div()
                        .id("inst-detail-play")
                        .h(px(36.0))
                        .px(px(18.0))
                        .rounded_full()
                        .bg(tokens.accent)
                        .shadow(tokens.shadow_button_glow())
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.accent_fg)
                        .cursor_pointer()
                        .hover(move |s| s.bg(tokens.accent_hover))
                        .on_click(move |_, _, cx| {
                            let v = cx.global::<AppState>().versions.clone();
                            v.update(cx, |s, cx| {
                                s.select_instance(launch_id.clone(), cx);
                                s.close_detail(cx);
                            });
                            AppState::set_route(cx, NavRoute::Home);
                            launch_actions::start_launch(cx);
                        })
                        .child(
                            Icon::new(IconName::Play)
                                .size(px(14.0))
                                .text_color(tokens.accent_fg),
                        )
                        .child(t!("versions.play_now").to_string()),
                ),
        )
}

fn render_detail_hero_identity(
    inst: &InstanceRecord,
    tokens: crate::theme::ThemeTokens,
) -> impl IntoElement {
    let loader_badge = loader_badge_label(&inst.manifest.loader);
    let badge_text = loader_badge
        .clone()
        .unwrap_or_else(|| t!("versions.loader_vanilla").to_string());
    let meta_text = match format_play_time_localized(inst.manifest.play_time_secs) {
        Some(play) => format!(
            "MC {} · {play} · {}",
            inst.manifest.mc_version,
            inst.instance_dir.display()
        ),
        None => format!(
            "MC {} · {}",
            inst.manifest.mc_version,
            inst.instance_dir.display()
        ),
    };

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .child(
            div()
                .id("inst-detail-back")
                .size(px(34.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_item)
                .border_1()
                .border_color(tokens.border_subtle)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(tokens.surface_item_hover))
                .on_click(|_, _, cx| {
                    let v = cx.global::<AppState>().versions.clone();
                    v.update(cx, |s, cx| s.close_detail(cx));
                })
                .child(
                    Icon::new(IconName::ArrowLeft)
                        .size(px(15.0))
                        .text_color(tokens.text_primary),
                ),
        )
        .child(
            PixelBlock::new(PixelBlockKind::from_seed(&inst.manifest.id), 56.0).rounded(px(10.0)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(17.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.text_strong)
                                .child(inst.manifest.name.clone()),
                        )
                        .child(
                            StatusBadge::new(badge_text).tone(if loader_badge.is_some() {
                                Tone::Accent
                            } else {
                                Tone::Neutral
                            }),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(tokens.text_muted)
                        .child(meta_text),
                ),
        )
}

fn render_export_tab(inst: &InstanceRecord, cx: &mut Context<VersionsPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let content_count = cx.global::<AppState>().resources.read(cx).items.len();

    div()
        .flex()
        .flex_row()
        .gap(px(16.0))
        .child(
            div().flex_1().child(
                SectionCard::new()
                    .title(t!("versions.export_format").to_string())
                    .subtitle(format!("{}-1.0.0.mrpack", inst.manifest.id))
                    .child(InlineHint::new(
                        Tone::Info,
                        t!("versions.export_v02_hint").to_string(),
                    )),
            ),
        )
        .child(
            div()
                .w(px(240.0))
                .p(px(16.0))
                .rounded(LayoutTokens::radius_card())
                .bg(tokens.surface_card)
                .border_1()
                .border_color(tokens.border_card)
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .child(t!("versions.export_include").to_string()),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.text_secondary)
                        .child(format!("{}: {}", t!("versions.tab_content"), content_count)),
                ),
        )
}
