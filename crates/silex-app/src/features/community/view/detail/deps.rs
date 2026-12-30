//! Modrinth 详情页前置依赖检查横幅与分组内前置资源卡片渲染。

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::{DependencyPlan, ProjectDetail, ProjectType};

use crate::features::community::core::CommunityStoreState;
use crate::features::community::core::icons::CachedIcon;
use crate::features::community::view::widgets::{ProjectIconProps, render_project_icon};
use crate::features::community::{
    actions as modrinth_actions, format_compact_count, install as modrinth_install,
    resolve_install_target,
};
use crate::ui::theme::{LayoutTokens, ThemeTokens};
use crate::ui::widgets::{InlineHint, StatusBadge, Tone};

const ESTIMATED_DEP_CARD_HEIGHT_PX: f32 = 76.0;
const ESTIMATED_DEP_HEADER_HEIGHT_PX: f32 = 40.0;

/// 估算版本分组抽屉内前置资源区域占据的高度。
pub(super) fn estimate_drawer_dep_height(
    has_req: bool,
    req_open: bool,
    req_len: usize,
    has_opt: bool,
    opt_open: bool,
    opt_len: usize,
) -> f32 {
    let req_h = if has_req {
        ESTIMATED_DEP_HEADER_HEIGHT_PX
            + if req_open {
                req_len as f32 * ESTIMATED_DEP_CARD_HEIGHT_PX
            } else {
                0.0
            }
    } else {
        0.0
    };
    let opt_h = if has_opt {
        ESTIMATED_DEP_HEADER_HEIGHT_PX
            + if opt_open {
                opt_len as f32 * ESTIMATED_DEP_CARD_HEIGHT_PX
            } else {
                0.0
            }
    } else {
        0.0
    };
    let label_h = if has_req || has_opt { 32.0 } else { 0.0 };
    req_h + opt_h + label_h
}

/// 渲染前置依赖预检结果横幅。
pub(super) fn render_dependency_banner(
    plan: Arc<DependencyPlan>,
    project_type: ProjectType,
    project_title: SharedString,
    installing: bool,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let dep_count = plan.dependencies.len();
    let skipped = plan.skipped_existing_projects.len();

    div()
        .w_full()
        .p(px(14.0))
        .rounded(LayoutTokens::radius_card())
        .bg(tokens.surface_card_elevated)
        .border_1()
        .border_color(tokens.accent.opacity(0.40))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .child(t!("downloads.dep_plan_title").to_string()),
                )
                .child(
                    Button::new("mr-dep-close-btn")
                        .icon(IconName::X)
                        .on_click(|_, _, cx| {
                            let mr = crate::features::community::CommunityStoreGlobal::entity(cx);
                            mr.update(cx, CommunityStoreState::clear_dependency_plan);
                        }),
                ),
        )
        .child(if dep_count == 0 {
            InlineHint::new(Tone::Success, t!("downloads.dep_none_needed").to_string())
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(tokens.text_secondary)
                        .child(t!("downloads.dep_to_install_count", count = dep_count).to_string()),
                )
                .child(div().flex().flex_row().flex_wrap().gap(px(6.0)).children(
                    plan.dependencies.iter().map(|dep| {
                        StatusBadge::new(format!("{} ({})", dep.name, dep.version_number))
                            .tone(Tone::Warning)
                    }),
                ))
                .into_any_element()
        })
        .when(skipped > 0, |col| {
            col.child(
                div()
                    .text_size(px(12.0))
                    .text_color(tokens.text_muted)
                    .child(t!("downloads.dep_skipped_count", count = skipped).to_string()),
            )
        })
        .child(
            div().flex().flex_row().justify_end().child(
                Button::new("mr-dep-install-btn")
                    .primary()
                    .icon(IconName::Download)
                    .disabled(installing)
                    .label(if installing {
                        t!("downloads.community_installing").to_string()
                    } else {
                        t!("downloads.dep_install_with_deps").to_string()
                    })
                    .on_click(move |_, _, cx| {
                        if let Some(target) = resolve_install_target(project_type, cx) {
                            modrinth_install::install_project_version(
                                cx,
                                project_title.to_string(),
                                plan.root.clone(),
                                target,
                            );
                        }
                    }),
            ),
        )
}

/// 分组前置资源区块渲染参数。
pub(super) struct DependencySectionProps<'a> {
    pub(super) header_id: (&'static str, usize),
    pub(super) section_key: String,
    pub(super) default_open: bool,
    pub(super) title: String,
    pub(super) dep_ids: &'a [String],
    pub(super) dep_projects: &'a HashMap<String, Arc<ProjectDetail>>,
    pub(super) dep_icons: &'a HashMap<String, CachedIcon>,
    pub(super) is_open: bool,
    pub(super) tokens: ThemeTokens,
}

/// 渲染分组内可折叠的必要/可选前置资源子区块。
pub(super) fn render_dependency_section(
    props: DependencySectionProps<'_>,
) -> impl IntoElement + use<> {
    let DependencySectionProps {
        header_id,
        section_key,
        default_open,
        title,
        dep_ids,
        dep_projects,
        dep_icons,
        is_open,
        tokens,
    } = props;
    let count = dep_ids.len();
    let mut section = div().w_full().flex().flex_col().gap(px(4.0)).child(
        div()
            .id(header_id)
            .w_full()
            .px(px(6.0))
            .py(px(6.0))
            .rounded(LayoutTokens::radius_sm())
            .cursor_pointer()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .hover(move |s| s.bg(tokens.surface_item_hover))
            .on_click(move |_, _, cx| {
                let mr = crate::features::community::CommunityStoreGlobal::entity(cx);
                mr.update(cx, |s, cx| {
                    s.toggle_dep_section(&section_key, default_open, cx);
                });
            })
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.text_strong)
                    .child(format!("{title} ({count})")),
            )
            .child(
                Icon::new(if is_open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .size(px(14.0))
                .text_color(tokens.text_muted),
            ),
    );

    if is_open {
        let mut list = div().w_full().flex().flex_col().gap(px(4.0));
        for (idx, dep_id) in dep_ids.iter().enumerate() {
            let detail = dep_projects.get(dep_id).map(AsRef::as_ref);
            let icon = dep_icons.get(dep_id).cloned();
            let card_id = header_id.1 * 100 + idx;
            list = list.child(render_dependency_card(
                card_id,
                SharedString::from(dep_id.clone()),
                detail,
                icon,
                tokens,
            ));
        }
        section = section.child(list);
    }

    section
}

fn render_dependency_card(
    card_id: usize,
    dep_id: SharedString,
    detail: Option<&ProjectDetail>,
    icon: Option<CachedIcon>,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let (title, description, downloads) = match detail {
        Some(p) => (
            SharedString::from(p.title.clone()),
            p.description.clone(),
            Some(p.downloads),
        ),
        None => (dep_id.clone(), String::new(), None),
    };

    let icon_el = render_project_icon(
        ProjectIconProps {
            img_id: SharedString::from(format!("mr-dep-icon-{card_id}-{dep_id}")),
            icon,
            fallback_icon: IconName::Puzzle,
            size: px(40.0),
            radius: px(8.0),
            fallback_icon_size: px(20.0),
            placeholder_border: false,
        },
        tokens,
    );

    div()
        .id(("mr-dep-card", card_id))
        .w_full()
        .px(px(10.0))
        .py(px(8.0))
        .rounded(LayoutTokens::radius_sm())
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .hover(move |s| {
            s.bg(tokens.surface_item_hover)
                .border_color(tokens.border_subtle)
        })
        .on_click(move |_, _, cx| {
            modrinth_actions::open_project_detail(cx, dep_id.to_string());
        })
        .child(div().flex_shrink_0().child(icon_el))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_strong)
                        .truncate()
                        .child(title),
                )
                .when(!description.is_empty(), |col| {
                    col.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.text_muted)
                            .truncate()
                            .child(description),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .text_size(px(11.5))
                        .text_color(tokens.text_subtle)
                        .when_some(downloads, |row, dl| {
                            row.child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(Icon::new(IconName::Download).size(px(11.5)))
                                    .child(format_compact_count(dl)),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .child(Icon::new(IconName::Globe).size(px(11.5)))
                                .child("Modrinth"),
                        ),
                ),
        )
        .child(
            Icon::new(IconName::ChevronRight)
                .size(px(14.0))
                .text_color(tokens.text_subtle),
        )
}
