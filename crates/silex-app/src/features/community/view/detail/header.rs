//! Modrinth 资源详情页头部摘要卡片与顶部快速版本筛选条。

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClipboardItem, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::{ProjectDetail, ProjectType};

use crate::app::{AppState, ToastKind};
use crate::features::community::core::icons::CachedIcon;
use crate::features::community::view::project_type_icon;
use crate::features::community::view::widgets::{
    ProjectIconProps, card_shell, render_project_icon,
};
use crate::features::community::{DetailVersionFilter, format_compact_count};
use crate::ui::theme::{LayoutTokens, ThemeTokens};
use crate::ui::widgets::{StatusBadge, Tone};

/// 渲染详情页顶部快速游戏版本系列筛选行（内嵌于合并控制卡片顶部）。
pub(super) fn render_detail_version_filter_row(
    major_series: &[String],
    has_snapshots: bool,
    active: &DetailVersionFilter,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let pills_strip = div()
        .id("mr-detail-ver-strip")
        .flex_1()
        .min_w_0()
        .flex()
        .flex_row()
        .flex_nowrap()
        .items_center()
        .gap(px(4.0))
        .overflow_x_scroll()
        .child(render_quick_version_pill(
            ("mr-detail-ver-all", 0usize),
            t!("downloads.community_all").to_string().into(),
            *active == DetailVersionFilter::All,
            tokens,
            |_, _, cx| {
                let mr = crate::features::community::CommunityStoreGlobal::entity(cx);
                mr.update(cx, |s, cx| {
                    s.set_detail_version_filter(DetailVersionFilter::All, cx);
                });
            },
        ))
        .children(major_series.iter().enumerate().map(|(idx, series)| {
            let is_active = matches!(active, DetailVersionFilter::Series(cur) if cur == series);
            let series_label: SharedString = series.clone().into();
            let series_click = series_label.clone();
            render_quick_version_pill(
                ("mr-detail-ver-series", idx),
                series_label,
                is_active,
                tokens,
                move |_, _, cx| {
                    let mr = crate::features::community::CommunityStoreGlobal::entity(cx);
                    mr.update(cx, |s, cx| {
                        s.set_detail_version_filter(
                            DetailVersionFilter::Series(series_click.to_string()),
                            cx,
                        );
                    });
                },
            )
        }))
        .when(has_snapshots, |row| {
            row.child(render_quick_version_pill(
                ("mr-detail-ver-snap", 0usize),
                t!("downloads.community_snapshots").to_string().into(),
                *active == DetailVersionFilter::Snapshots,
                tokens,
                |_, _, cx| {
                    let mr = crate::features::community::CommunityStoreGlobal::entity(cx);
                    mr.update(cx, |s, cx| {
                        s.set_detail_version_filter(DetailVersionFilter::Snapshots, cx);
                    });
                },
            ))
        });

    div()
        .w_full()
        .px(px(2.0))
        .flex()
        .flex_row()
        .flex_nowrap()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens.text_muted)
                .flex_shrink_0()
                .whitespace_nowrap()
                .child(t!("downloads.community_detail_version_filter").to_string()),
        )
        .child(pills_strip)
}

fn render_quick_version_pill<F>(
    id: (&'static str, usize),
    label: SharedString,
    active: bool,
    tokens: ThemeTokens,
    on_click: F,
) -> impl IntoElement + use<F>
where
    F: Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
{
    div()
        .id(id)
        .flex_shrink_0()
        .whitespace_nowrap()
        .px(px(8.0))
        .py(px(3.5))
        .rounded(LayoutTokens::radius_pill())
        .cursor_pointer()
        .text_size(px(12.5))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .bg(if active {
            tokens.accent
        } else {
            gpui_kit::transparent_black()
        })
        .text_color(if active {
            tokens.accent_fg
        } else {
            tokens.accent
        })
        .hover(move |s| {
            if active {
                s.bg(tokens.accent)
            } else {
                s.bg(tokens.accent.opacity(0.14))
            }
        })
        .on_click(on_click)
        .child(label)
}

/// 渲染详情页项目头部摘要卡片（图标、标题、简介、统计徽章与外链操作）。
pub(super) fn render_project_header(
    project: &ProjectDetail,
    project_icon: Option<CachedIcon>,
    project_type: ProjectType,
    is_installed: bool,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let modrinth_url = build_modrinth_url(project, project_type);
    let mcmod_url = silex_content::mcmod::project_wiki_url(
        project.project_type.unwrap_or(project_type),
        &project.slug,
        &project.title,
    );
    let title: SharedString = project.title.clone().into();
    let copy_title = title.clone();

    let header_icon = render_project_icon(
        ProjectIconProps {
            img_id: gpui_kit::SharedString::from(format!("mr-detail-icon-{}", project.id)),
            icon: project_icon,
            fallback_icon: project_type_icon(project_type),
            size: px(116.0),
            radius: px(14.0),
            fallback_icon_size: px(46.0),
            placeholder_border: true,
        },
        tokens,
    );

    card_shell(tokens)
        .p(px(18.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(20.0))
        .child(header_icon)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(px(18.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(tokens.text_strong)
                                .child(title),
                        )
                        .when(is_installed, |row| {
                            row.child(
                                StatusBadge::new(t!("downloads.installed").to_string())
                                    .tone(Tone::Neutral),
                            )
                        }),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(tokens.text_secondary)
                        .child(project.description.clone()),
                )
                .child(
                    div()
                        .pt(px(4.0))
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child(
                            StatusBadge::new(format!(
                                "{} {}",
                                format_compact_count(project.downloads),
                                t!("downloads.community_downloads_label")
                            ))
                            .tone(Tone::Accent),
                        )
                        .child(
                            StatusBadge::new(format!(
                                "{} {}",
                                format_compact_count(project.followers),
                                t!("downloads.community_follows_label")
                            ))
                            .tone(Tone::Neutral),
                        )
                        .children(
                            project
                                .loaders
                                .iter()
                                .take(6)
                                .map(|l| StatusBadge::new(l.clone()).tone(Tone::Info)),
                        )
                        .children(
                            project
                                .categories
                                .iter()
                                .take(6)
                                .map(|c| StatusBadge::new(c.clone())),
                        ),
                )
                .child(
                    div()
                        .pt(px(6.0))
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            Button::new("mr-detail-open-modrinth")
                                .small()
                                .icon(IconName::Globe)
                                .label(t!("downloads.community_open_modrinth").to_string())
                                .on_click(move |_, _, cx| cx.open_url(&modrinth_url)),
                        )
                        .child(
                            Button::new("mr-detail-open-mcmod")
                                .small()
                                .icon(IconName::BookOpen)
                                .label(t!("downloads.community_open_mcmod").to_string())
                                .on_click(move |_, _, cx| cx.open_url(&mcmod_url)),
                        )
                        .child(
                            Button::new("mr-detail-copy-name")
                                .small()
                                .icon(IconName::Copy)
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copy_title.to_string(),
                                    ));
                                    AppState::push_toast(
                                        cx,
                                        ToastKind::Success,
                                        t!("downloads.community_name_copied").to_string(),
                                    );
                                }),
                        ),
                ),
        )
}

fn build_modrinth_url(project: &ProjectDetail, project_type: ProjectType) -> String {
    let segment = match project.project_type.unwrap_or(project_type) {
        ProjectType::Mod => "mod",
        ProjectType::Modpack => "modpack",
        ProjectType::ResourcePack => "resourcepack",
        ProjectType::Shader => "shader",
        ProjectType::DataPack => "datapack",
        ProjectType::Unknown => "project",
    };
    let key = if project.slug.trim().is_empty() {
        project.id.as_str()
    } else {
        project.slug.as_str()
    };
    format!("https://modrinth.com/{segment}/{key}")
}
