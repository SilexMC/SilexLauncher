//! Modrinth 社区资源检索结果卡片列表（固定行高视口裁剪、弹簧滑动悬停高亮与瀑布流入场）。

mod hover;
mod pagination;
mod row;

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::ProjectType;

use crate::app::downloads::DownloadTaskItem;
use crate::features::community::view::CommunityView;
use crate::features::community::view::list::hover::{
    HitListLayout, compute_hover_spring, compute_visible_range, render_hover_backdrop,
    render_list_viewport_probe,
};
use crate::features::community::view::list::pagination::render_pagination_bar;
use crate::features::community::view::list::row::{HitRowProps, render_hit_row};
use crate::features::community::view::widgets::card_shell;
use crate::features::community::view::{project_type_icon, project_type_title};
use crate::features::community::{actions as modrinth_actions, compute_pagination};
use crate::ui::theme::ThemeTokens;
use crate::ui::widgets::motion::{CascadeMotion, cascade_row_entrance};
use crate::ui::widgets::{EmptyState, InlineHint, Tone};

/// 社区搜索结果列表单行固定高度（像素），用于视口裁剪与悬停滑块解析定位。
pub(crate) const HIT_ROW_HEIGHT: f32 = 92.0;

/// 仅对首屏前 12 行启用瀑布流入场动画，避免滚动长列表时产生不必要的弹簧状态。
const CASCADE_ANIMATION_LIMIT: usize = 12;

struct ResultListSnapshot {
    total_rows: usize,
    total_hits: u32,
    offset: u32,
    limit: u32,
    searching: bool,
    last_error: Option<String>,
    first_project_id: Option<SharedString>,
    has_target_instance: bool,
}

fn read_result_list_snapshot(cx: &Context<CommunityView>) -> ResultListSnapshot {
    let mr = crate::features::community::CommunityStoreGlobal::entity(cx).read(cx);
    let ver = crate::features::instances::InstanceStoreGlobal::entity(cx).read(cx);
    ResultListSnapshot {
        total_rows: mr.search.hits.len(),
        total_hits: mr.search.total_hits,
        offset: mr.search.offset,
        limit: mr.search.limit,
        searching: mr.search.searching,
        last_error: mr.last_error.clone(),
        first_project_id: mr
            .search
            .hits
            .first()
            .map(|h| SharedString::from(h.project_id.clone())),
        has_target_instance: !ver.instances.is_empty(),
    }
}

fn render_loading_state(project_type: ProjectType, tokens: ThemeTokens) -> impl IntoElement {
    card_shell(tokens).py(px(36.0)).child(EmptyState::new(
        project_type_icon(project_type),
        t!("common.loading").to_string(),
    ))
}

fn render_empty_state(project_type: ProjectType, tokens: ThemeTokens) -> impl IntoElement {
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
    )
}

fn render_results_header(
    project_type: ProjectType,
    total_hits: u32,
    searching: bool,
    tokens: ThemeTokens,
) -> impl IntoElement {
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
        })
}

fn render_virtualized_hit_card(
    snapshot: &ResultListSnapshot,
    project_type: ProjectType,
    scroll_handle: &ScrollHandle,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut Context<CommunityView>,
) -> impl IntoElement {
    let total_rows = snapshot.total_rows;
    let hovered_state = window.use_keyed_state("mr-hit-hovered-idx", cx, |_, _| None::<usize>);
    let layout_state = window.use_keyed_state("mr-hit-list-layout", cx, |_, _| {
        Rc::new(RefCell::new(HitListLayout::default()))
    });
    let layout_rc = Rc::clone(layout_state.read(cx));
    let hovered_idx = (*hovered_state.read(cx)).filter(|&i| i < total_rows);

    let hover_indicator = compute_hover_spring(total_rows, hovered_idx, &layout_rc, window, cx);

    let scroll_y = f32::from(-scroll_handle.offset().y).max(0.0);
    let viewport_h = f32::from(scroll_handle.bounds().size.height);
    let list_top_in_content = layout_rc.borrow().list_top_in_content.unwrap_or(0.0);
    let (start, end) = compute_visible_range(total_rows, scroll_y, viewport_h, list_top_in_content);
    layout_rc.borrow_mut().rendered_range = (start, end);

    let reveal_key = (
        project_type,
        snapshot.offset,
        snapshot.first_project_id.clone(),
    );
    let row_entrances: Vec<(usize, f32, Pixels)> = (start..end)
        .map(|idx| {
            let (opacity, offset_y) = if idx < CASCADE_ANIMATION_LIMIT {
                cascade_row_entrance(
                    "mr-hit-row",
                    reveal_key.clone(),
                    idx,
                    CascadeMotion::new(22, 10.0),
                    window,
                    cx,
                )
            } else {
                (1.0_f32, px(0.0))
            };
            (idx, opacity, offset_y)
        })
        .collect();

    let top_spacer = start as f32 * HIT_ROW_HEIGHT;
    let bottom_spacer = total_rows.saturating_sub(end) as f32 * HIT_ROW_HEIGHT;

    let hovered_for_container = hovered_state.clone();
    let mut inner_list = div()
        .id("mr-hit-list-container")
        .relative()
        .w_full()
        .flex()
        .flex_col()
        .on_hover(move |&is_hovered, window, cx| {
            if !is_hovered {
                modrinth_actions::cancel_hover_prefetch_debounce(cx);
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
        .child(render_list_viewport_probe(
            total_rows,
            scroll_handle.clone(),
            Rc::clone(&layout_rc),
        ))
        .when_some(hover_indicator, |el, (top, height, opacity)| {
            el.child(render_hover_backdrop(top, height, opacity, tokens))
        });

    if top_spacer > 0.0 {
        inner_list = inner_list.child(div().w_full().h(px(top_spacer)).flex_shrink_0());
    }

    let show_quick_install = project_type != ProjectType::Modpack && snapshot.has_target_instance;
    {
        let dl_entity = crate::app::downloads::DownloadStoreGlobal::entity(cx);
        let mr = crate::features::community::CommunityStoreGlobal::entity(cx).read(cx);
        let dl = dl_entity.read(cx);
        let installed_ids = &mr.install.installed_snapshot.project_ids;
        let installing_ids = &mr.install.installing_project_ids;

        for (idx, opacity, offset_y) in row_entrances {
            let Some(hit) = mr.search.hits.get(idx) else {
                continue;
            };
            let icon = hit.icon_url.as_deref().and_then(|u| mr.cached_icon(u));
            let is_installed = show_quick_install && installed_ids.contains(&hit.project_id);
            let install_ratio = if show_quick_install {
                dl.running_task_for_project(&hit.project_id)
                    .map(DownloadTaskItem::progress_ratio)
            } else {
                None
            };
            let is_installing = show_quick_install
                && (installing_ids.contains(&hit.project_id) || install_ratio.is_some());

            inner_list = inner_list.child(
                div()
                    .w_full()
                    .h(px(HIT_ROW_HEIGHT))
                    .flex_shrink_0()
                    .relative()
                    .top(offset_y)
                    .opacity(opacity)
                    .child(render_hit_row(HitRowProps {
                        idx,
                        hit,
                        icon,
                        project_type,
                        show_quick_install,
                        is_installed,
                        is_installing,
                        install_ratio,
                        hovered_state: hovered_state.clone(),
                        tokens,
                    })),
            );
        }
    }

    if bottom_spacer > 0.0 {
        inner_list = inner_list.child(div().w_full().h(px(bottom_spacer)).flex_shrink_0());
    }

    card_shell(tokens).p(px(10.0)).child(inner_list)
}

/// 渲染搜索结果列表（视口裁剪）、错误/空状态与底部分页栏。
pub(super) fn render_result_list(
    project_type: ProjectType,
    scroll_handle: &ScrollHandle,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut Context<CommunityView>,
) -> impl IntoElement + use<> {
    let mut snapshot = read_result_list_snapshot(cx);
    let pagination = compute_pagination(
        snapshot.offset,
        snapshot.limit,
        snapshot.total_hits,
        snapshot.total_rows,
    );
    let mut col = div().w_full().flex().flex_col().gap(px(12.0));

    if let Some(err) = snapshot.last_error.take() {
        col = col.child(InlineHint::new(Tone::Danger, err));
    }

    if snapshot.searching && snapshot.total_rows == 0 {
        return col.child(render_loading_state(project_type, tokens));
    }

    if snapshot.total_rows == 0 {
        return col.child(render_empty_state(project_type, tokens));
    }

    let list_card =
        render_virtualized_hit_card(&snapshot, project_type, scroll_handle, tokens, window, cx);

    col.child(render_results_header(
        project_type,
        snapshot.total_hits,
        snapshot.searching,
        tokens,
    ))
    .child(list_card)
    .child(render_pagination_bar(
        snapshot.offset,
        snapshot.limit,
        pagination,
        tokens,
    ))
}
