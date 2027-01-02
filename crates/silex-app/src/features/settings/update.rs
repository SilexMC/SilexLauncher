//! 设置页「更新」分区入口模块：状态机定义、异步任务与子视图聚合。

mod panel;
mod release_notes;
mod tasks;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Context, IntoElement, ParentElement, Styled, div, px};
use rust_i18n::t;
use silex_core::updater::{ReleaseInfo, SemVer};

use crate::app::AppState;
use crate::features::settings::SettingsPage;
use crate::features::settings::general::section_heading;
use crate::ui::theme::SilexTheme;

pub(super) const RELEASES_PAGE_URL: &str = "https://github.com/SilexMC/SilexLauncher/releases";

/// 设置页「更新」分区的显式状态机（仅由用户手动交互驱动）。
#[derive(Debug, Clone, Default)]
pub(in crate::features::settings) enum UpdaterUiState {
    /// 初始态：尚未手动检查过更新。
    #[default]
    Idle,
    /// 正在向 GitHub Releases API 查询最新版本。
    Checking,
    /// 当前已是最新可用版本。
    UpToDate {
        /// 远端最新可用标签名。
        latest_tag: String,
    },
    /// 仓库目前没有符合条件的公开 Release。
    NoReleases,
    /// 检测到新版本，等待用户决定是否下载安装。
    Available {
        /// 新版本元数据与平台资产信息。
        release: Box<ReleaseInfo>,
    },
    /// 正在流式下载更新包。
    Downloading {
        /// 目标版本元数据。
        release: Box<ReleaseInfo>,
        /// 已下载字节数。
        downloaded: u64,
        /// 总字节数（未知时为 `None`）。
        total: Option<u64>,
    },
    /// 正在校验文件、替换主程序并准备重启。
    Applying {
        /// 目标版本元数据。
        release: Box<ReleaseInfo>,
    },
    /// 检查、下载或替换过程中发生错误。
    Error {
        /// 错误诊断详情。
        message: String,
        /// 若在下载/替换阶段失败，保留目标版本以便重试或打开网页。
        release: Option<Box<ReleaseInfo>>,
    },
}

impl UpdaterUiState {
    /// 判断当前是否处于检查、下载或替换等不可重入忙态。
    pub(super) fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Checking | Self::Downloading { .. } | Self::Applying { .. }
        )
    }

    /// 将当前状态机中持有的 `ReleaseInfo` 原地移出至 `Error` 状态，避免整块克隆。
    pub(super) fn transition_to_error(&mut self, message: String) {
        let prev = std::mem::replace(self, Self::Idle);
        let release = match prev {
            Self::Available { release }
            | Self::Downloading { release, .. }
            | Self::Applying { release } => Some(release),
            Self::Error { release, .. } => release,
            _ => None,
        };
        *self = Self::Error { message, release };
    }
}

/// 渲染「更新」设置区。
pub(super) fn render_update_section(
    page: &SettingsPage,
    cx: &mut Context<SettingsPage>,
) -> impl IntoElement {
    let tokens = SilexTheme::tokens(cx);
    let mono = cx.theme().mono_font_family.clone();

    div()
        .h_full()
        .min_h_0()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(section_heading(
            t!("settings.cat_update").to_string(),
            tokens,
        ))
        .child(panel::render_update_card(page, mono, tokens, cx))
}

/// 解析当前生效的「检查更新包含预发布版本」开关（从全局配置读取，未显式配置时按当前版本号自动推断）。
pub(super) fn effective_include_prerelease(cx: &App) -> bool {
    cx.global::<AppState>()
        .config
        .update_include_prerelease
        .unwrap_or_else(|| {
            SemVer::parse(env!("CARGO_PKG_VERSION")).is_some_and(|v| v.is_prerelease())
        })
}

pub(super) fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/features/settings/update.rs"]
mod tests;
