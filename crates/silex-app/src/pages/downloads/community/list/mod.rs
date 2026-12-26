//! Modrinth 社区资源检索结果卡片列表（含弹簧滑动悬停高亮与瀑布流入场）。

mod hover;
mod pagination;

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::Button;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, canvas, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::{ProjectType, SearchHit};

use crate::components::motion::cascade_row_entrance;
use crate::components::{EmptyState, InlineHint, StatusBadge, Tone};
use crate::pages::downloads::DownloadsPage;
use crate::pages::downloads::community::list::hover::{
    HitListLayout, compute_hover_spring, render_hover_backdrop, render_list_origin_probe,
};
use crate::pages::downloads::community::list::pagination::render_pagination_bar;
use crate::pages::downloads::community::widgets::{card_shell, render_project_icon};
use crate::pages::downloads::community::{project_type_icon, project_type_title};
use crate::state::AppState;
use crate::state::downloads::community::icons::CachedIcon;
use crate::state::downloads::community::{
    actions as modrinth_actions, compute_pagination, format_compact_count,
};
use crate::theme::{LayoutTokens, ThemeTokens};

/// 渲染搜索结果列表、错误/空状态与底部分页栏。
pub(super) fn render_result_list(
    project_type: ProjectType,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement + use<> {
    let (hits, total_hits, offset, limit, searching, last_error) = {
        let mr = cx.global::<AppState>().community.read(cx);
        let hits_with_icons: Vec<(SearchHit, Option<CachedIcon>)> = mr
            .hits
            .iter()
            .map(|hit| {
                let icon = hit.icon_url.as_deref().and_then(|u| mr.cached_icon(u));
                (hit.clone(), icon)
            })
            .collect();
        (
            hits_with_icons,
            mr.total_hits,
            mr.offset,
            mr.limit,
            mr.searching,
            mr.last_error.clone(),
        )
    };

    let pagination = compute_pagination(offset, limit, total_hits, hits.len());
    let mut col = div().w_full().flex().flex_col().gap(px(12.0));

    if let Some(err) = last_error {
        col = col.child(InlineHint::new(Tone::Danger, err));
    }

    if searching && hits.is_empty() {
        return col.child(card_shell(tokens).py(px(36.0)).child(EmptyState::new(
            project_type_icon(project_type),
            t!("common.loading").to_string(),
        )));
    }

    if hits.is_empty() {
        return col.child(
            card_shell(tokens).py(px(36.0)).child(
                EmptyState::new(
                    project_type_icon(project_type),
                    t!("downloads.community_empty_title").to_string(),
                )
                .description(t!("downloads.community_empty_desc").to_string())
                .action(
                    Button::new("mr-empty-retry-btn")
                        .icon(IconName::RefreshCw)
                        .label(t!("common.retry").to_string())
                        .on_click(|_, _, cx| modrinth_actions::search_projects(cx, true)),
                ),
            ),
        );
    }

    let hovered_state = window.use_keyed_state("mr-hit-hovered-idx", cx, |_, _| None::<usize>);
    let layout_state = window.use_keyed_state("mr-hit-list-layout", cx, |_, _| {
        Rc::new(RefCell::new(HitListLayout::default()))
    });
    let layout_rc = layout_state.read(cx).clone();
    let hovered_idx = (*hovered_state.read(cx)).filter(|&i| i < hits.len());

    let hover_indicator = compute_hover_spring(hits.len(), hovered_idx, &layout_rc, window, cx);

    let reveal_key = (
        project_type,
        offset,
        hits.first().map(|(h, _)| h.project_id.clone()),
    );

    let hovered_for_container = hovered_state.clone();
    let mut inner_list = div()
        .id("mr-hit-list-container")
        .relative()
        .w_full()
        .flex()
        .flex_col()
        .on_hover(move |&is_hovered, window, cx| {
            if !is_hovered {
                let mut changed = false;
                hovered_for_container.update(cx, |cur, _cx| {
                    if cur.is_some() {
                        *cur = None;
                        changed = true;
                    }
                });
                if changed {
                    window.refresh();
                }
            }
        })
        .child(render_list_origin_probe(layout_rc.clone()))
        .when_some(hover_indicator, |el, (top, height, opacity)| {
            el.child(render_hover_backdrop(top, height, opacity, tokens))
        });

    for (idx, (hit, icon)) in hits.into_iter().enumerate() {
        let (opacity, offset_y) =
            cascade_row_entrance("mr-hit-row", reveal_key.clone(), idx, 22, 10.0, window, cx);
        inner_list = inner_list.child(div().opacity(opacity).mt(offset_y).child(render_hit_row(
            idx,
            hit,
            icon,
            project_type,
            hovered_state.clone(),
            layout_rc.clone(),
            tokens,
        )));
    }

    let list_card = card_shell(tokens).p(px(10.0)).child(inner_list);

    col = col
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(2.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.text_muted)
                        .child(
                            t!(
                                "downloads.community_results_count",
                                category = project_type_title(project_type),
                                count = total_hits
                            )
                            .to_string(),
                        ),
                )
                .when(searching, |row| {
                    row.child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.text_muted)
                            .child(t!("common.loading").to_string()),
                    )
                }),
        )
        .child(list_card)
        .child(render_pagination_bar(offset, limit, pagination, tokens));

    col
}

fn render_hit_row(
    idx: usize,
    hit: SearchHit,
    icon: Option<CachedIcon>,
    project_type: ProjectType,
    hovered_state: Entity<Option<usize>>,
    layout_rc: Rc<RefCell<HitListLayout>>,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let project_id = hit.project_id.clone();
    let downloads_label = format_compact_count(hit.downloads);
    let follows_label = format_compact_count(hit.follows);
    let row_group: SharedString = format!("mr-hit-group-{idx}").into();

    div()
        .id(("mr-hit-card", idx))
        .group(row_group.clone())
        .relative()
        .w_full()
        .px(px(12.0))
        .py(px(11.0))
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
                }
            }
        })
        .on_click(move |_, _, cx| modrinth_actions::open_project_detail(cx, project_id.clone()))
        .child(
            div().absolute().inset_0().child(
                canvas(
                    move |bounds, window, _cx| {
                        let mut layout = layout_rc.borrow_mut();
                        let Some(oy) = layout.origin_y else {
                            return;
                        };
                        if idx >= layout.row_rects.len() {
                            layout.row_rects.resize(idx + 1, None);
                        }
                        let next = (bounds.origin.y - oy, bounds.size.height);
                        let changed = layout.row_rects[idx].is_none_or(|(py_y, py_h)| {
                            (py_y - next.0).abs() > px(0.5) || (py_h - next.1).abs() > px(0.5)
                        });
                        if changed {
                            layout.row_rects[idx] = Some(next);
                            window.request_animation_frame();
                        }
                    },
                    |_, _, _, _| {},
                )
                .size_full(),
            ),
        )
        .child(render_project_icon(
            SharedString::from(format!("mr-hit-icon-{idx}")),
            icon,
            project_type_icon(project_type),
            px(64.0),
            px(10.0),
            px(28.0),
            true,
            tokens,
        ))
        .child(render_hit_body(hit, row_group.clone(), tokens))
        .child(render_hit_stats(downloads_label, follows_label, tokens))
        .child(
            div()
                .text_color(tokens.text_muted)
                .group_hover(row_group, move |s| s.text_color(tokens.accent))
                .child(Icon::new(IconName::ChevronRight).size(px(15.0))),
        )
}

fn render_hit_body(
    hit: SearchHit,
    row_group: SharedString,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let tags: Vec<String> = if hit.display_categories.is_empty() {
        hit.categories.iter().take(4).cloned().collect()
    } else {
        hit.display_categories.iter().take(4).cloned().collect()
    };

    div()
        .flex_1()
        .min_w_0()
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
                        .truncate()
                        .child(hit.title),
                )
                .when(!hit.author.trim().is_empty(), |row| {
                    row.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.text_muted)
                            .flex_shrink_0()
                            .child(
                                t!("downloads.community_by_author", author = hit.author)
                                    .to_string(),
                            ),
                    )
                }),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(tokens.text_secondary)
                .truncate()
                .child(hit.description),
        )
        .when(!tags.is_empty(), |col| {
            col.child(
                div()
                    .pt(px(2.0))
                    .flex()
                    .flex_row()
                    .flex_wrap()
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
