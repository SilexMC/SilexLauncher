//! 应用运行时图标与矢量资产源（`SilexAssets`）。
//!
//! 组合内嵌的原创 Silex 燧石晶体徽标 SVG 与 `gpui_kit::assets::AllAssets` 全量图标库，
//! 避免默认精简资产包缺失 `hexagon.svg` / `terminal.svg` / `box.svg` 等图标导致刷屏报错。

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

/// 原创 Silex 燧石晶体徽标资源路径（使用 `currentColor` 以便跟随主题着色）。
#[allow(dead_code)]
pub(crate) const SILEX_LOGO_PATH: &str = "icons/silex-logo.svg";

/// 原创 20x20 燧石晶体 SVG（1:1 复刻冻结原型 `DesignPrototype/src/components/topHeader.ts`）。
const SILEX_LOGO_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 24 24" fill="none"><path d="M12 2L20 7.5L17 19.5L12 22L7 19.5L4 7.5L12 2Z" stroke="currentColor" stroke-width="1.8" fill="currentColor" fill-opacity="0.16"/><path d="M12 2V22M4 7.5L12 12L20 7.5" stroke="currentColor" stroke-width="1.5" stroke-opacity="0.8"/></svg>"#;

/// SilexLauncher 统一资产源。
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SilexAssets;

impl AssetSource for SilexAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == SILEX_LOGO_PATH {
            return Ok(Some(Cow::Borrowed(SILEX_LOGO_SVG)));
        }
        gpui_kit::assets::AllAssets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut entries = gpui_kit::assets::AllAssets.list(path)?;
        if SILEX_LOGO_PATH.starts_with(path)
            && !entries
                .iter()
                .any(|entry| entry.as_ref() == SILEX_LOGO_PATH)
        {
            entries.push(SharedString::from(SILEX_LOGO_PATH));
        }
        Ok(entries)
    }
}
