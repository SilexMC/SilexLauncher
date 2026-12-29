//! Modrinth 搜索结果底部分页导航与每页条数选择器。

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::Button;
use gpui_kit::{
    FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, px,
};
use rust_i18n::t;

use crate::app::AppState;
use crate::app::preferences::{COMMUNITY_PAGE_SIZE_OPTIONS, clamp_community_page_size};
use crate::features::community::{
    CommunityStoreGlobal, PaginationInfo, actions as modrinth_actions,
};
use crate::ui::theme::{LayoutTokens, ThemeTokens};

/// 渲染搜索结果分页栏（范围摘要、每页条数切换与上下页按钮）。
pub(super) fn render_pagination_bar(
    offset: u32,
    limit: u32,
    info: PaginationInfo,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let prev_offset = offset.saturating_sub(limit);
    let next_offset = offset.saturating_add(limit);

    let page_size_selector = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .child(
            div()
                .pr(px(2.0))
                .text_size(px(12.0))
                .text_color(tokens.text_muted)
                .child(t!("downloads.community_per_page").to_string()),
        )
        .children(COMMUNITY_PAGE_SIZE_OPTIONS.iter().map(|&size| {
            let active = limit == size;
            div()
                .id(("mr-page-size-chip", size as usize))
                .px(px(8.0))
                .py(px(3.0))
                .rounded(LayoutTokens::radius_pill())
                .bg(if active {
                    tokens.accent_soft
                } else {
                    tokens.surface_item
                })
                .border_1()
                .border_color(if active {
                    tokens.accent.opacity(0.55)
                } else {
                    tokens.border_subtle
                })
                .text_size(px(12.0))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active {
                    tokens.accent
                } else {
                    tokens.text_secondary
                })
                .cursor_pointer()
                .hover(move |s| {
                    s.bg(if active {
                        tokens.accent_soft
                    } else {
                        tokens.surface_item_hover
                    })
                    .border_color(tokens.accent.opacity(0.45))
                })
                .on_click(move |_, _, cx| {
                    if !active {
                        let clamped = clamp_community_page_size(size);
                        AppState::update_config(cx, move |cfg| cfg.community_page_size = clamped);
                        let community = CommunityStoreGlobal::entity(cx);
                        let should_reload = community.update(cx, |state, cx| {
                            if state.search.limit == clamped {
                                return false;
                            }
                            state.search.limit = clamped;
                            state.search.offset = 0;
                            cx.notify();
                            state.search.loaded_project_type.is_some()
                        });
                        if should_reload {
                            modrinth_actions::search_projects(cx, true);
                        }
                    }
                })
                .child(size.to_string())
        }));

    div()
        .w_full()
        .pt(px(4.0))
        .pb(px(10.0))
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(14.0))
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
                .child(page_size_selector),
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
