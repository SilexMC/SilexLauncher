//! 实例库磁贴网格视图（搜索栏、排序切换、目录选择器与正方形实例磁贴）。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, PathPromptOptions,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_core::instance::InstanceSummary;

use crate::components::{EmptyState, PixelBlock, PixelBlockKind, StatusBadge, Tone};
use crate::pages::versions::VersionsPage;
use crate::state::versions::actions as version_actions;
use crate::state::{AppState, InstanceSort, NavRoute};
use crate::theme::{LayoutTokens, SilexTheme};

/// 渲染实例库顶栏与正方形磁贴网格。
pub(crate) fn render_instance_grid(
    page: &VersionsPage,
    cx: &mut Context<VersionsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let versions = cx.global::<AppState>().versions.read(cx);
    let sort = versions.sort;
    let active_id = versions.active_instance().map(|i| i.id.clone());
    let mc_dir_text = cx
        .global::<AppState>()
        .config
        .minecraft_dir
        .display()
        .to_string();
    let list: Vec<InstanceSummary> = versions.filtered_instances().into_iter().cloned().collect();

    div()
        .id("versions-grid-page")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .p(px(LayoutTokens::PAGE_PADDING))
        .flex()
        .flex_col()
        .gap(px(18.0))
        .child(render_grid_header(page, sort, &mc_dir_text, cx))
        .child(if list.is_empty() {
            render_empty_grid(cx).into_any_element()
        } else {
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(14.0))
                .children(list.into_iter().enumerate().map(|(idx, inst)| {
                    let is_active = active_id.as_deref() == Some(inst.id.as_str());
                    render_instance_tile(idx, &inst, is_active, tokens)
                }))
                .into_any_element()
        })
}

fn render_grid_header(
    page: &VersionsPage,
    sort: InstanceSort,
    mc_dir_text: &str,
    cx: &mut Context<VersionsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let sort_label = match sort {
        InstanceSort::LastPlayed => t!("versions.sort_last_played").to_string(),
        InstanceSort::Name => t!("versions.sort_name").to_string(),
    };

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(20.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(tokens.text_strong)
                        .child(t!("versions.title").to_string()),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(tokens.text_muted)
                        .child(mc_dir_text.to_owned()),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div().w(px(210.0)).child(
                        Input::new(&page.search_input).prefix(
                            Icon::new(IconName::Search)
                                .size(px(14.0))
                                .text_color(tokens.text_muted),
                        ),
                    ),
                )
                .child(
                    Button::new("versions-toggle-sort")
                        .icon(IconName::ArrowUpDown)
                        .label(sort_label)
                        .on_click(|_, _, cx| {
                            let versions = cx.global::<AppState>().versions.clone();
                            versions.update(cx, |s, cx| s.toggle_sort(cx));
                        }),
                )
                .child(
                    Button::new("versions-switch-dir")
                        .label(t!("versions.switch_mc_dir").to_string())
                        .on_click(|_, _, cx| {
                            let receiver = cx.prompt_for_paths(PathPromptOptions {
                                files: false,
                                directories: true,
                                multiple: false,
                                prompt: None,
                            });
                            cx.spawn(async move |cx| {
                                if let Ok(Ok(Some(paths))) = receiver.await
                                    && let Some(dir) = paths.into_iter().next()
                                {
                                    cx.update(|cx| {
                                        version_actions::switch_minecraft_dir(cx, dir);
                                    });
                                }
                            })
                            .detach();
                        }),
                )
                .child(
                    Button::new("versions-refresh")
                        .label(t!("common.refresh").to_string())
                        .on_click(|_, _, cx| {
                            let (mc_dir, isolation, versions) = {
                                let app = cx.global::<AppState>();
                                (
                                    app.config.minecraft_dir.clone(),
                                    app.config.isolation,
                                    app.versions.clone(),
                                )
                            };
                            versions.update(cx, |s, cx| s.refresh_instances(mc_dir, isolation, cx));
                        }),
                ),
        )
}

fn render_instance_tile(
    idx: usize,
    inst: &InstanceSummary,
    is_active: bool,
    tokens: crate::theme::ThemeTokens,
) -> impl IntoElement + use<> {
    let inst_id = inst.id.clone();
    let iso_label = if inst.isolated {
        t!("home.isolated_badge").to_string()
    } else {
        t!("home.shared_badge").to_string()
    };

    div()
        .id(("inst-tile", idx))
        .w(px(176.0))
        .p(px(12.0))
        .rounded(LayoutTokens::radius_card())
        .bg(if is_active {
            tokens.surface_card_elevated
        } else {
            tokens.surface_card
        })
        .border_1()
        .border_color(if is_active {
            tokens.accent
        } else {
            tokens.border_card
        })
        .shadow(tokens.shadow_card())
        .flex()
        .flex_col()
        .gap(px(10.0))
        .cursor_pointer()
        .hover(move |s| {
            s.bg(tokens.surface_card_hover).border_color(if is_active {
                tokens.accent
            } else {
                tokens.border_strong
            })
        })
        .on_click(move |_, _, cx| {
            version_actions::open_instance_detail(cx, inst_id.clone());
        })
        .child(
            div()
                .w_full()
                .h(px(120.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(if is_active {
                    tokens.accent_soft
                } else {
                    tokens.surface_item
                })
                .border_1()
                .border_color(tokens.border_subtle)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    PixelBlock::new(PixelBlockKind::from_seed(&inst.id), 72.0).rounded(px(10.0)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .overflow_hidden()
                        .child(inst.id.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(tokens.text_muted)
                                .child(format!("Java {}", inst.required_java_major)),
                        )
                        .child(StatusBadge::new(iso_label).tone(if inst.isolated {
                            Tone::Accent
                        } else {
                            Tone::Neutral
                        })),
                ),
        )
}

fn render_empty_grid(cx: &mut Context<VersionsPage>) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    div()
        .w_full()
        .py(px(48.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .child(
            EmptyState::new(IconName::Box, t!("versions.empty_title").to_string())
                .description(t!("versions.empty_desc").to_string())
                .action(
                    Button::new("versions-empty-go-downloads")
                        .primary()
                        .label(t!("home.install_new").to_string())
                        .on_click(|_, _, cx| AppState::set_route(cx, NavRoute::Downloads)),
                ),
        )
}
