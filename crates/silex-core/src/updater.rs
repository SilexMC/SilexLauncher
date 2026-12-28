//! 启动器手动检查更新与 GitHub Release 下载自更新模块。
//!
//! 本模块不提供任何后台定时或启动自动检查逻辑，所有网络请求均由用户在界面手动触发。

mod apply;
mod fallback;
mod github;
mod html_parse;
mod replace;
mod version;

#[cfg(test)]
#[path = "../tests/unit/updater.rs"]
mod tests;

pub use apply::{UpdateDownloadProgress, download_update_asset};
pub use github::{
    DEFAULT_GITHUB_OWNER, DEFAULT_GITHUB_REPO, ReleaseAsset, ReleaseInfo, UpdateCheckOptions,
    UpdateCheckResult, check_github_release, select_platform_asset,
};
pub use replace::{apply_downloaded_update, cleanup_old_binary};
pub use version::SemVer;
