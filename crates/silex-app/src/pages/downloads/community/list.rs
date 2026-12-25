//! Modrinth 社区资源检索结果卡片列表与分页导航栏。

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::button::Button;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::{ProjectType, SearchHit};

use crate::components::{EmptyState, InlineHint, StatusBadge, Tone};
use crate::pages::downloads::DownloadsPage;
use crate::pages::downloads::community::{project_type_icon, project_type_title};
use crate::state::AppState;
use crate::state::modrinth::{
    PaginationInfo, actions as modrinth_actions, compute_pagination, format_compact_count,
};
use crate::theme::{LayoutTokens, ThemeTokens};

/// 渲染搜索结果列表、错误/空状态与底部分页栏。
pub(super) fn render_result_list(
    project_type: ProjectType,
    tokens: ThemeTokens,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement + use<> {
    let (hits, total_hits, offset, limit, searching, last_error) = {
        let mr = cx.global::<AppState>().modrinth.read(cx);
        (
            mr.hits.clone(),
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
                ),
        )
        .children(
            hits.into_iter()
                .enumerate()
                .map(|(idx, hit)| render_hit_card(idx, hit, project_type, tokens)),
        )
        .child(render_pagination_bar(offset, limit, pagination, tokens));

    col
}

fn card_shell(tokens: ThemeTokens) -> gpui_kit::Div {
    div()
        .w_full()
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card)
        .border_1()
        .border_color(tokens.border_card)
        .shadow(tokens.shadow_card())
}

fn render_hit_card(
    idx: usize,
    hit: SearchHit,
    project_type: ProjectType,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let project_id = hit.project_id.clone();
    let tags: Vec<String> = if hit.display_categories.is_empty() {
        hit.categories.iter().take(4).cloned().collect()
    } else {
        hit.display_categories.iter().take(4).cloned().collect()
    };
    let downloads_label = format_compact_count(hit.downloads);
    let follows_label = format_compact_count(hit.follows);

    card_shell(tokens)
        .id(("mr-hit-card", idx))
        .p(px(14.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(14.0))
        .cursor_pointer()
        .hover(move |s| {
            s.bg(tokens.surface_card_hover)
                .border_color(tokens.accent.opacity(0.45))
        })
        .on_click(move |_, _, cx| modrinth_actions::open_project_detail(cx, project_id.clone()))
        .child(
            div()
                .size(px(44.0))
                .flex_shrink_0()
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.accent_soft)
                .border_1()
                .border_color(tokens.accent.opacity(0.30))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(project_type_icon(project_type))
                        .size(px(20.0))
                        .text_color(tokens.accent),
                ),
        )
        .child(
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
                }),
        )
        .child(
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
                ),
        )
        .child(
            Icon::new(IconName::ChevronRight)
                .size(px(15.0))
                .text_color(tokens.text_muted),
        )
}

fn render_pagination_bar(
    offset: u32,
    limit: u32,
    info: PaginationInfo,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let prev_offset = offset.saturating_sub(limit);
    let next_offset = offset.saturating_add(limit);

    div()
        .w_full()
        .pt(px(4.0))
        .pb(px(10.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .text_size(px(12.5))
                .text_color(tokens.text_muted)
                .child(
                    t!(
                        "downloads.community_page_range",
                        start = info.start,
                        end = info.end,
                        total = info.total,
                        page = info.page,
                        pages = info.total_pages
                    )
                    .to_string(),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    Button::new("mr-prev-page-btn")
                        .icon(IconName::ArrowLeft)
                        .label(t!("downloads.community_prev_page").to_string())
                        .disabled(!info.has_prev)
                        .on_click(move |_, _, cx| {
                            if info.has_prev {
                                modrinth_actions::search_page(cx, prev_offset);
                            }
                        }),
                )
                .child(
                    Button::new("mr-next-page-btn")
                        .label(t!("downloads.community_next_page").to_string())
                        .disabled(!info.has_next)
                        .on_click(move |_, _, cx| {
                            if info.has_next {
                                modrinth_actions::search_page(cx, next_offset);
                            }
                        }),
                ),
        )
}
