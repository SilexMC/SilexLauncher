//! Modrinth 社区资源检索结果卡片列表（含弹簧滑动悬停高亮与瀑布流入场）。

mod hover;
mod pagination;

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Entity, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, px,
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
use crate::state::downloads::DownloadCategory;
use crate::state::downloads::community::icons::CachedIcon;
use crate::state::downloads::community::{
    actions as modrinth_actions, compute_pagination, format_compact_count,
    install as modrinth_install,
};
use crate::theme::{LayoutTokens, ThemeTokens};

/// 渲染搜索结果列表、错误/空状态与底部分页栏。
pub(super) fn render_result_list(
    project_type: ProjectType,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut Context<DownloadsPage>,
) -> impl IntoElement + use<> {
    let (
        hits,
        total_hits,
        offset,
        limit,
        searching,
        last_error,
        installed_project_ids,
        installing_project_ids,
        installing_progress,
        has_target_instance,
    ) = {
        let app = cx.global::<AppState>();
        let mr = app.community.read(cx);
        let ver = app.instances.read(cx);
        let dl = app.downloads.read(cx);
        let hits_with_icons: Vec<(SearchHit, Option<CachedIcon>)> = mr
            .hits
            .iter()
            .map(|hit| {
                let icon = hit.icon_url.as_deref().and_then(|u| mr.cached_icon(u));
                (hit.clone(), icon)
            })
            .collect();
        let progress_map: std::collections::HashMap<String, f32> = hits_with_icons
            .iter()
            .filter_map(|(hit, _)| {
                dl.running_task_for_project(&hit.project_id)
                    .map(|task| (hit.project_id.clone(), task.progress_ratio()))
            })
            .collect();
        let has_target = !ver.instances.is_empty();
        (
            hits_with_icons,
            mr.total_hits,
            mr.offset,
            mr.limit,
            mr.searching,
            mr.last_error.clone(),
            mr.installed_snapshot.project_ids.clone(),
            mr.installing_project_ids.clone(),
            progress_map,
            has_target,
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
        .child(render_list_origin_probe(layout_rc.clone()))
        .when_some(hover_indicator, |el, (top, height, opacity)| {
            el.child(render_hover_backdrop(top, height, opacity, tokens))
        });

    let show_quick_install = project_type != ProjectType::Modpack && has_target_instance;

    for (idx, (hit, icon)) in hits.into_iter().enumerate() {
        let is_installed = show_quick_install && installed_project_ids.contains(&hit.project_id);
        let install_ratio = installing_progress.get(&hit.project_id).copied();
        let is_installing = show_quick_install
            && (installing_project_ids.contains(&hit.project_id) || install_ratio.is_some());
        let (opacity, offset_y) =
            cascade_row_entrance("mr-hit-row", reveal_key.clone(), idx, 22, 10.0, window, cx);
        inner_list = inner_list.child(div().opacity(opacity).mt(offset_y).child(render_hit_row(
            HitRowProps {
                idx,
                hit,
                icon,
                project_type,
                show_quick_install,
                is_installed,
                is_installing,
                install_ratio,
                hovered_state: hovered_state.clone(),
                layout_rc: layout_rc.clone(),
                tokens,
            },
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

struct HitRowProps {
    idx: usize,
    hit: SearchHit,
    icon: Option<CachedIcon>,
    project_type: ProjectType,
    show_quick_install: bool,
    is_installed: bool,
    is_installing: bool,
    install_ratio: Option<f32>,
    hovered_state: Entity<Option<usize>>,
    layout_rc: Rc<RefCell<HitListLayout>>,
    tokens: ThemeTokens,
}

fn render_hit_row(props: HitRowProps) -> impl IntoElement + use<> {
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
        layout_rc,
        tokens,
    } = props;
    let project_id = hit.project_id.clone();
    let project_id_for_hover = hit.project_id.clone();
    let project_id_for_install = hit.project_id.clone();
    let title_for_install = hit.title.clone();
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
                    modrinth_actions::schedule_hover_prefetch(cx, project_id_for_hover.clone());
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
        .when(show_quick_install, |row| {
            row.child(render_hit_install_action(
                idx,
                project_id_for_install,
                title_for_install,
                project_type,
                is_installed,
                is_installing,
                install_ratio,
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

#[allow(clippy::too_many_arguments)]
fn render_hit_install_action(
    idx: usize,
    project_id: String,
    title: String,
    project_type: ProjectType,
    is_installed: bool,
    is_installing: bool,
    install_ratio: Option<f32>,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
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
                    let dl = cx.global::<AppState>().downloads.clone();
                    dl.update(cx, |s, cx| s.set_category(DownloadCategory::Tasks, cx));
                })
                .child(Icon::new(IconName::Download).size(px(13.0)))
                .child(label),
        );
    } else {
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
                        project_id.clone(),
                        title.clone(),
                        project_type,
                    );
                }),
        );
    }

    wrap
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
