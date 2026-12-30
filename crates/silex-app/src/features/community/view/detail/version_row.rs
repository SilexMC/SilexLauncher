//! Modrinth 详情页单条版本行渲染（版本通道徽章、元数据摘要与安装按钮）。

use std::borrow::Cow;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{Disableable as _, Icon};
use gpui_kit::{
    Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};
use rust_i18n::t;
use silex_content::modrinth::{ProjectType, ProjectVersion, VersionType};

use crate::app::downloads::DownloadCategory;
use crate::features::community::{
    format_compact_count, format_file_size, install as modrinth_install, required_dependency_count,
    resolve_install_target,
};
use crate::ui::theme::{LayoutTokens, ThemeTokens};

/// 单条版本行渲染参数。
pub(super) struct VersionRowProps<'a> {
    pub(super) key: (usize, usize),
    pub(super) versions: &'a Arc<[ProjectVersion]>,
    pub(super) ver_idx: usize,
    pub(super) ver: &'a ProjectVersion,
    pub(super) project_type: ProjectType,
    pub(super) project_title: SharedString,
    pub(super) modpack_input: Option<Entity<InputState>>,
    pub(super) installing: bool,
    pub(super) install_ratio: Option<f32>,
    pub(super) is_installed: bool,
    pub(super) tokens: ThemeTokens,
}

/// 渲染单条可安装版本行。
pub(super) fn render_version_row(props: VersionRowProps<'_>) -> impl IntoElement + use<> {
    let VersionRowProps {
        key,
        versions,
        ver_idx,
        ver,
        project_type,
        project_title,
        modpack_input,
        installing,
        install_ratio,
        is_installed,
        tokens,
    } = props;
    let row_id = key.0 * 1000 + key.1;
    let info = render_version_row_info(ver, tokens);
    let actions = render_version_row_actions(
        VersionRowActionsProps {
            row_id,
            versions,
            ver_idx,
            project_type,
            project_title,
            modpack_input,
            installing,
            install_ratio,
            is_installed,
        },
        tokens,
    );

    div()
        .id(("mr-ver-row-el", row_id))
        .w_full()
        .px(px(10.0))
        .py(px(8.0))
        .rounded(LayoutTokens::radius_sm())
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .hover(move |s| {
            s.bg(tokens.surface_item_hover)
                .border_color(tokens.border_subtle)
        })
        .child(info)
        .child(actions)
}

fn render_version_row_info(ver: &ProjectVersion, tokens: ThemeTokens) -> impl IntoElement + use<> {
    let (ch_letter, ch_bg, ch_fg) = match ver.version_type {
        VersionType::Release => ("R", tokens.status_success_bg, tokens.status_success),
        VersionType::Beta => ("B", tokens.status_warning_bg, tokens.status_warning),
        VersionType::Alpha => ("A", tokens.status_danger_bg, tokens.status_danger),
        VersionType::Unknown => ("?", tokens.surface_item, tokens.text_muted),
    };

    let primary_label: &str = ver
        .primary_file()
        .map(|f| {
            f.filename
                .strip_suffix(".jar")
                .or_else(|| f.filename.strip_suffix(".zip"))
                .or_else(|| f.filename.strip_suffix(".mrpack"))
                .unwrap_or(&f.filename)
        })
        .filter(|s| !s.is_empty())
        .unwrap_or(ver.version_number.as_str());

    let mut meta_parts: Vec<Cow<'_, str>> = vec![Cow::Borrowed(primary_label)];
    let req_deps = required_dependency_count(ver);
    if req_deps > 0 {
        meta_parts.push(Cow::Owned(
            t!("downloads.dep_count_inline", count = req_deps).to_string(),
        ));
    }
    if let Some(file) = ver.primary_file() {
        meta_parts.push(Cow::Owned(format_file_size(file.size)));
    }
    if ver.downloads > 0 {
        meta_parts.push(Cow::Owned(
            t!(
                "downloads.ver_downloads_inline",
                count = format_compact_count(ver.downloads)
            )
            .to_string(),
        ));
    }
    let meta_line = meta_parts.join("  |  ");

    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .child(
            div()
                .flex_shrink_0()
                .size(px(32.0))
                .rounded(px(8.0))
                .bg(ch_bg)
                .border_1()
                .border_color(ch_fg.opacity(0.35))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.0))
                .font_weight(FontWeight::BOLD)
                .text_color(ch_fg)
                .child(ch_letter),
        )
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
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.text_strong)
                        .truncate()
                        .child(ver.name.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.text_muted)
                        .truncate()
                        .child(meta_line),
                ),
        )
}

struct VersionRowActionsProps<'a> {
    row_id: usize,
    versions: &'a Arc<[ProjectVersion]>,
    ver_idx: usize,
    project_type: ProjectType,
    project_title: SharedString,
    modpack_input: Option<Entity<InputState>>,
    installing: bool,
    install_ratio: Option<f32>,
    is_installed: bool,
}

fn render_version_row_actions(
    props: VersionRowActionsProps<'_>,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let VersionRowActionsProps {
        row_id,
        versions,
        ver_idx,
        project_type,
        project_title,
        modpack_input,
        installing,
        install_ratio,
        is_installed,
    } = props;
    let mut row = div()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0));

    if is_installed {
        row = row.child(
            div()
                .h(px(30.0))
                .px(px(12.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_item)
                .border_1()
                .border_color(tokens.border_subtle)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens.text_muted)
                .child(Icon::new(IconName::Check).size(px(14.0)))
                .child(t!("downloads.installed").to_string()),
        );
    } else if let Some(ratio) = install_ratio {
        let pct = (ratio * 100.0).round() as u32;
        let label = if pct > 0 {
            format!("{} {pct}%", t!("downloads.community_installing"))
        } else {
            t!("downloads.community_installing").to_string()
        };
        row = row.child(
            div()
                .id(("mr-ver-installing-pill", row_id))
                .h(px(30.0))
                .px(px(12.0))
                .rounded(LayoutTokens::radius_sm())
                .bg(tokens.surface_card_elevated)
                .border_1()
                .border_color(tokens.border_strong)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens.text_secondary)
                .cursor_pointer()
                .hover(move |s| {
                    s.bg(tokens.surface_item_hover)
                        .text_color(tokens.text_strong)
                })
                .on_click(|_, _, cx| {
                    let dl = crate::app::downloads::DownloadStoreGlobal::entity(cx);
                    dl.update(cx, |s, cx| s.set_category(DownloadCategory::Tasks, cx));
                })
                .child(Icon::new(IconName::Download).size(px(14.0)))
                .child(label),
        );
    } else {
        let versions_for_click = Arc::clone(versions);
        row = row.child(
            Button::new(("mr-install-ver", row_id))
                .primary()
                .icon(IconName::Download)
                .disabled(installing)
                .label(if installing {
                    t!("downloads.community_installing").to_string()
                } else {
                    t!("downloads.install").to_string()
                })
                .on_click(move |_, _, cx| {
                    let Some(ver) = versions_for_click.get(ver_idx) else {
                        return;
                    };
                    if project_type == ProjectType::Modpack {
                        let name = modpack_input
                            .as_ref()
                            .map(|inp| inp.read(cx).value().to_string());
                        modrinth_install::install_modpack_version(
                            cx,
                            project_title.to_string(),
                            ver.clone(),
                            name,
                        );
                    } else if let Some(target) = resolve_install_target(project_type, cx) {
                        modrinth_install::install_project_version(
                            cx,
                            project_title.to_string(),
                            ver.clone(),
                            target,
                        );
                    }
                }),
        );
    }

    row
}
