//! 实例资源与全局资源库行共用的类别图标、双语标签与 40x40 图标盒组件。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::{
    IntoElement, ObjectFit, ParentElement, SharedString, Styled, StyledImage as _, div, img, px,
};
use rust_i18n::t;
use silex_content::modrinth::UpdateDependencyPlan;
use silex_content::store::{InstanceResourceView, ResourceKind};
use silex_core::config::ModListStyle;

use crate::features::instances::resources::helpers::{
    format_authors_summary, resource_display_name, resource_file_name,
};
use crate::ui::icon_cache::CachedIcon;
use crate::ui::theme::{LayoutTokens, ThemeTokens};

/// 单条实例资源行的轻量渲染快照（避免每帧深拷贝 `InstanceResourceView` 与更新候选）。
pub(super) struct ResourceRowSnapshot {
    pub(super) kind: ResourceKind,
    pub(super) enabled: bool,
    pub(super) relative_path: SharedString,
    pub(super) primary_title: String,
    pub(super) project_subtitle: Option<String>,
    pub(super) version_text: String,
    pub(super) version_subtitle: Option<String>,
    pub(super) icon: Option<CachedIcon>,
    pub(super) has_update: bool,
}

impl ResourceRowSnapshot {
    /// 从借用的资源视图提取本帧渲染所需的轻量展示字段。
    pub(super) fn from_view(
        view: &InstanceResourceView,
        icon: Option<CachedIcon>,
        has_update: bool,
        mod_list_style: ModListStyle,
    ) -> Self {
        let kind = view.reference.kind;
        let enabled = view.reference.enabled;
        let relative_path: SharedString = view.reference.relative_path.clone().into();
        let file_name = resource_file_name(&view.reference.relative_path);
        let version_text = view
            .blob
            .as_ref()
            .and_then(|b| b.metadata.version.as_deref())
            .filter(|v| !v.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| file_name.clone());

        let (primary_title, project_subtitle, version_subtitle) = match mod_list_style {
            ModListStyle::FileOnly => (file_name, None, None),
            ModListStyle::TitleAndFile | ModListStyle::FileAndTitle => {
                let display_name = resource_display_name(view);
                let author_or_kind = view
                    .blob
                    .as_ref()
                    .and_then(|b| format_authors_summary(&b.metadata.authors))
                    .unwrap_or_else(|| kind_label(kind));
                if matches!(mod_list_style, ModListStyle::TitleAndFile) {
                    (display_name, Some(author_or_kind), Some(file_name))
                } else {
                    let sub = if display_name != file_name {
                        display_name
                    } else {
                        author_or_kind.clone()
                    };
                    (file_name, Some(sub), Some(author_or_kind))
                }
            }
        };

        Self {
            kind,
            enabled,
            relative_path,
            primary_title,
            project_subtitle,
            version_text,
            version_subtitle,
            icon,
            has_update,
        }
    }
}

/// 根据资源类别返回对应的回退图标。
pub(super) fn kind_icon(kind: ResourceKind) -> IconName {
    match kind {
        ResourceKind::Mod => IconName::Puzzle,
        ResourceKind::ResourcePack => IconName::Palette,
        ResourceKind::ShaderPack => IconName::Sparkles,
        _ => IconName::Box,
    }
}

/// 根据资源类别返回双语短标签。
pub(super) fn kind_label(kind: ResourceKind) -> String {
    match kind {
        ResourceKind::Mod => t!("versions.filter_mods").to_string(),
        ResourceKind::ResourcePack => t!("versions.filter_resourcepacks").to_string(),
        ResourceKind::ShaderPack => t!("versions.filter_shaders").to_string(),
        _ => t!("versions.filter_all").to_string(),
    }
}

/// 渲染资源行左侧 40x40 图标容器（优先归档内嵌图，否则回退类别图标）。
pub(super) fn render_resource_icon(
    icon: Option<CachedIcon>,
    kind: ResourceKind,
    enabled: bool,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let icon_box = div()
        .size(px(40.0))
        .flex_shrink_0()
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_item)
        .border_1()
        .border_color(tokens.border_subtle)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center();

    if let Some(cached) = icon {
        let mut inner = div()
            .size_full()
            .overflow_hidden()
            .rounded(LayoutTokens::radius_sm());
        if cached.light_backdrop {
            inner = inner.bg(gpui_kit::rgb(0xFFFFFF));
        }
        icon_box.child(
            inner.child(
                img(cached.image)
                    .size_full()
                    .rounded(LayoutTokens::radius_sm())
                    .object_fit(ObjectFit::Cover),
            ),
        )
    } else {
        icon_box.child(
            Icon::new(kind_icon(kind))
                .size(px(18.0))
                .text_color(if enabled {
                    tokens.accent
                } else {
                    tokens.text_muted
                }),
        )
    }
}

/// 构造批量更新横幅中的缺失前置依赖摘要文案。
pub(super) fn format_missing_deps_summary(plan: &UpdateDependencyPlan) -> Option<String> {
    if plan.missing_dependencies.is_empty() {
        return None;
    }
    let names: Vec<&str> = plan
        .missing_dependencies
        .iter()
        .take(3)
        .map(|req| {
            let name = req.version.name.trim();
            if !name.is_empty() {
                name
            } else {
                req.version
                    .primary_file()
                    .map_or(req.version.project_id.as_str(), |f| f.filename.as_str())
            }
        })
        .collect();
    let mut joined = names.join("、");
    if plan.missing_dependencies.len() > 3 {
        joined.push_str("...");
    }
    Some(
        t!(
            "versions.content_updates_new_deps",
            count = plan.missing_dependencies.len(),
            names = joined
        )
        .to_string(),
    )
}
