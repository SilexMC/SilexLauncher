//! Minecraft 原版清单分组规则（含愚人节版识别）与单行版本条目渲染。

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, px,
};
use rust_i18n::t;
use silex_core::minecraft::{VersionEntry, VersionType};

use crate::ui::theme::{LayoutTokens, ThemeTokens};
use crate::ui::widgets::{PixelBlock, PixelBlockKind, StatusBadge, Tone};

/// 原版版本手风琴分组类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ManifestGroup {
    /// 正式版。
    Release,
    /// 预览/快照版。
    Snapshot,
    /// 远古版（Beta / Alpha）。
    Old,
    /// 愚人节彩蛋版。
    AprilFools,
}

impl ManifestGroup {
    /// 返回分组元素 ID、本地化标题与对应的像素方块类型。
    pub(crate) fn meta(self) -> (&'static str, String, PixelBlockKind) {
        match self {
            Self::Release => (
                "dl-acc-release",
                t!("downloads.releases").to_string(),
                PixelBlockKind::Grass,
            ),
            Self::Snapshot => (
                "dl-acc-snapshot",
                t!("downloads.snapshots").to_string(),
                PixelBlockKind::Command,
            ),
            Self::Old => (
                "dl-acc-old",
                t!("downloads.old_versions").to_string(),
                PixelBlockKind::Stone,
            ),
            Self::AprilFools => (
                "dl-acc-april-fools",
                t!("downloads.april_fools").to_string(),
                PixelBlockKind::Obsidian,
            ),
        }
    }
}

/// 单行原版版本条目渲染参数。
#[derive(Clone, Copy)]
pub(crate) struct VersionRowProps<'a> {
    pub(crate) row_id: (&'static str, usize),
    pub(crate) entry: &'a VersionEntry,
    pub(crate) block_kind: PixelBlockKind,
    pub(crate) installed: bool,
    pub(crate) is_first: bool,
    pub(crate) is_last: bool,
}

/// 渲染单个 Minecraft 版本条目行（像素方块 + 版本号/发布日期 + 已安装徽章或右箭头）。
pub(crate) fn render_version_row(
    props: VersionRowProps<'_>,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let VersionRowProps {
        row_id,
        entry,
        block_kind,
        installed,
        is_first,
        is_last,
    } = props;
    let pick_id = entry.id.clone();
    let date_short = entry
        .release_time
        .get(..10)
        .unwrap_or(&entry.release_time)
        .to_owned();

    div()
        .id(row_id)
        .w_full()
        .px(px(16.0))
        .py(px(10.0))
        .when(is_first, |row| row.rounded_t(LayoutTokens::radius_card()))
        .when(is_last, |row| row.rounded_b(LayoutTokens::radius_card()))
        .when(!is_last, |row| {
            row.border_b_1().border_color(tokens.border_subtle)
        })
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .cursor_pointer()
        .hover(move |s| s.bg(tokens.surface_item_hover))
        .on_click(move |_, _, cx| {
            let dl = crate::features::downloads::DownloadStoreGlobal::entity(cx);
            dl.update(cx, |s, cx| s.select_version(Some(pick_id.clone()), cx));
        })
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(PixelBlock::new(block_kind, 32.0).rounded(px(6.0)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_strong)
                                .child(entry.id.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(tokens.text_muted)
                                .child(date_short),
                        ),
                ),
        )
        .child(if installed {
            StatusBadge::new(t!("downloads.installed").to_string())
                .tone(Tone::Success)
                .into_any_element()
        } else {
            Icon::new(IconName::ChevronRight)
                .size(px(15.0))
                .text_color(tokens.text_muted)
                .into_any_element()
        })
}

/// 判断版本号是否属于 Mojang 愚人节彩蛋版本。
pub(crate) fn is_april_fools(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    const PATTERNS: &[&str] = &[
        "20w14infinite",
        "22w13oneblockatatime",
        "23w13a_or_b",
        "24w14potato",
        "25w14craftmine",
        "15w14a",
        "3d shareware",
        "1.rv-pre1",
    ];
    PATTERNS.iter().any(|p| lower.contains(p))
}

/// 将单个版本条目归类至对应手风琴分组。
pub(crate) fn classify_version(entry: &VersionEntry) -> ManifestGroup {
    if is_april_fools(&entry.id) {
        return ManifestGroup::AprilFools;
    }
    match entry.version_type {
        VersionType::Release => ManifestGroup::Release,
        VersionType::Snapshot => ManifestGroup::Snapshot,
        VersionType::OldBeta | VersionType::OldAlpha | VersionType::Unknown => ManifestGroup::Old,
    }
}

/// 将清单列表拆分为正式版、预览版、远古版、愚人节版四组引用。
pub(crate) fn partition_versions(
    versions: &[VersionEntry],
) -> (
    Vec<&VersionEntry>,
    Vec<&VersionEntry>,
    Vec<&VersionEntry>,
    Vec<&VersionEntry>,
) {
    let (mut rel, mut snap, mut old, mut april) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for entry in versions {
        match classify_version(entry) {
            ManifestGroup::Release => rel.push(entry),
            ManifestGroup::Snapshot => snap.push(entry),
            ManifestGroup::Old => old.push(entry),
            ManifestGroup::AprilFools => april.push(entry),
        }
    }
    (rel, snap, old, april)
}
