//! Modrinth 社区资源检索结果固定行高单行渲染组件。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Entity, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::{ProjectType, SearchHit};

use crate::app::downloads::DownloadCategory;
use crate::features::community::core::icons::CachedIcon;
use crate::features::community::view::list::HIT_ROW_HEIGHT;
use crate::features::community::view::project_type_icon;
use crate::features::community::view::widgets::{ProjectIconProps, render_project_icon};
use crate::features::community::{
    actions as modrinth_actions, collapse_single_line, format_compact_count,
    install as modrinth_install,
};
use crate::ui::theme::{LayoutTokens, ThemeTokens};
use crate::ui::widgets::StatusBadge;

/// 单行搜索结果卡片渲染参数（借用 `SearchHit`，避免整页克隆）。
pub(super) struct HitRowProps<'a> {
    pub(super) idx: usize,
    pub(super) hit: &'a SearchHit,
    pub(super) icon: Option<CachedIcon>,
    pub(super) project_type: ProjectType,
    pub(super) show_quick_install: bool,
    pub(super) is_installed: bool,
    pub(super) is_installing: bool,
    pub(super) install_ratio: Option<f32>,
    pub(super) hovered_state: Entity<Option<usize>>,
    pub(super) tokens: ThemeTokens,
}

/// 渲染固定高度（`HIT_ROW_HEIGHT`）的单条社区搜索结果行。
pub(super) fn render_hit_row(props: HitRowProps<'_>) -> impl IntoElement + use<> {
    let HitRowProps {
        idx,
        hit,
        icon,
        project_type,
        show_quick_install,
        is_installed,
        is_installing,
        install_ratio,
        hovered_state,
        tokens,
    } = props;
    let project_id: SharedString = hit.project_id.clone().into();
    let project_id_for_hover = project_id.clone();
    let downloads_label = format_compact_count(hit.downloads);
    let follows_label = format_compact_count(hit.follows);
    let row_group: SharedString = format!("mr-hit-group-{idx}").into();

    div()
        .id(("mr-hit-card", idx))
        .group(row_group.clone())
        .relative()
        .w_full()
        .h(px(HIT_ROW_HEIGHT))
        .overflow_hidden()
        .px(px(12.0))
        .rounded(LayoutTokens::radius_sm())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(14.0))
        .cursor_pointer()
        .on_hover(move |&is_hovered, window, cx| {
            if is_hovered {
                let mut changed = false;
                hovered_state.update(cx, |cur, _cx| {
                    if *cur != Some(idx) {
                        *cur = Some(idx);
                        changed = true;
                    }
                });
                if changed {
                    window.refresh();
                    modrinth_actions::schedule_hover_prefetch(cx, project_id_for_hover.to_string());
                }
            }
        })
        .on_click({
            let project_id = project_id.clone();
            move |_, _, cx| modrinth_actions::open_project_detail(cx, project_id.to_string())
        })
        .child(render_project_icon(
            ProjectIconProps {
                img_id: SharedString::from(format!("mr-hit-icon-{idx}")),
                icon,
                fallback_icon: project_type_icon(project_type),
                size: px(64.0),
                radius: px(10.0),
                fallback_icon_size: px(28.0),
                placeholder_border: true,
            },
            tokens,
        ))
        .child(render_hit_body(hit, row_group.clone(), tokens))
        .child(render_hit_stats(downloads_label, follows_label, tokens))
        .when(show_quick_install, |row| {
            row.child(render_hit_install_action(
                HitInstallActionProps {
                    idx,
                    project_id,
                    title: hit.title.as_str(),
                    project_type,
                    is_installed,
                    is_installing,
                    install_ratio,
                },
                tokens,
            ))
        })
        .child(
            div()
                .text_color(tokens.text_muted)
                .group_hover(row_group, move |s| s.text_color(tokens.accent))
                .child(Icon::new(IconName::ChevronRight).size(px(15.0))),
        )
}

struct HitInstallActionProps<'a> {
    idx: usize,
    project_id: SharedString,
    title: &'a str,
    project_type: ProjectType,
    is_installed: bool,
    is_installing: bool,
    install_ratio: Option<f32>,
}

fn render_hit_install_action(
    props: HitInstallActionProps<'_>,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let HitInstallActionProps {
        idx,
        project_id,
        title,
        project_type,
        is_installed,
        is_installing,
        install_ratio,
    } = props;
    let mut wrap = div()
        .id(("mr-hit-action-wrap", idx))
        .flex_shrink_0()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation());

    if is_installed {
        wrap = wrap.child(
            div()
                .h(px(28.0))
                .px(px(10.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_item)
                .border_1()
                .border_color(tokens.border_subtle)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens.text_muted)
                .child(Icon::new(IconName::Check).size(px(13.0)))
                .child(t!("downloads.installed").to_string()),
        );
    } else if is_installing {
        let ratio = install_ratio.unwrap_or(0.0);
        let pct = (ratio * 100.0).round() as u32;
        let label = if pct > 0 {
            format!("{} {pct}%", t!("downloads.community_installing"))
        } else {
            t!("downloads.community_installing").to_string()
        };
        wrap = wrap.child(
            div()
                .id(("mr-hit-installing-pill", idx))
                .h(px(28.0))
                .px(px(10.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_card_elevated)
                .border_1()
                .border_color(tokens.border_strong)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens.text_secondary)
                .cursor_pointer()
                .hover(move |s| {
                    s.bg(tokens.surface_item_hover)
                        .text_color(tokens.text_strong)
                })
                .on_click(|_, _, cx| {
                    cx.stop_propagation();
                    let dl = crate::app::downloads::DownloadStoreGlobal::entity(cx);
                    dl.update(cx, |s, cx| s.set_category(DownloadCategory::Tasks, cx));
                })
                .child(Icon::new(IconName::Download).size(px(13.0)))
                .child(label),
        );
    } else {
        let title_owned = title.to_owned();
        wrap = wrap.child(
            Button::new(("mr-hit-install-btn", idx))
                .small()
                .primary()
                .icon(IconName::Download)
                .label(t!("downloads.install").to_string())
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    modrinth_install::quick_install_project(
                        cx,
                        project_id.to_string(),
                        title_owned.clone(),
                        project_type,
                    );
                }),
        );
    }

    wrap
}

fn render_hit_body(
    hit: &SearchHit,
    row_group: SharedString,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let tags: Vec<String> = if hit.display_categories.is_empty() {
        hit.categories.iter().take(4).cloned().collect()
    } else {
        hit.display_categories.iter().take(4).cloned().collect()
    };
    let author = collapse_single_line(&hit.author);
    let author_label = if author.is_empty() {
        None
    } else {
        Some(t!("downloads.community_by_author", author = author).to_string())
    };
    let title = collapse_single_line(&hit.title);
    let description = collapse_single_line(&hit.description);

    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .min_w_0()
                .child(
                    div()
                        .text_size(px(14.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .group_hover(row_group, move |s| s.text_color(tokens.accent))
                        .whitespace_nowrap()
                        .truncate()
                        .child(title),
                )
                .when_some(author_label, |row, label| {
                    row.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.text_muted)
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .child(label),
                    )
                }),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .text_size(px(12.5))
                .text_color(tokens.text_secondary)
                .whitespace_nowrap()
                .overflow_hidden()
                .truncate()
                .child(description),
        )
        .when(!tags.is_empty(), |col| {
            col.child(
                div()
                    .h(px(22.0))
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .children(tags.into_iter().map(StatusBadge::new)),
            )
        })
}

fn render_hit_stats(
    downloads_label: String,
    follows_label: String,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    div()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .items_end()
        .gap(px(4.0))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.text_strong)
                .child(format!(
                    "{} {}",
                    downloads_label,
                    t!("downloads.community_downloads_label")
                )),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(tokens.text_muted)
                .child(format!(
                    "{} {}",
                    follows_label,
                    t!("downloads.community_follows_label")
                )),
        )
}
