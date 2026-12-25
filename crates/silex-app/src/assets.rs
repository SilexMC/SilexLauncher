//! 应用运行时图标与矢量资产源（`SilexAssets`）。
//!
//! 组合内嵌的 `assets/` 静态 SVG（原创燧石徽标与四大 Mod Loader 图标）及
//! `gpui_kit::assets::AllAssets` 全量图标库，避免精简资产包缺失 Lucide 图标报错。

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

/// 原创 Silex 燧石晶体徽标资源路径（使用 `currentColor` 以便跟随主题着色）。
#[allow(dead_code)]
pub(crate) const SILEX_LOGO_PATH: &str = "icons/silex-logo.svg";

/// Fabric 加载器图标资源路径（对应 `crates/silex-app/assets/icons/loader-fabric.svg`）。
pub(crate) const LOADER_FABRIC_PATH: &str = "icons/loader-fabric.svg";
/// NeoForge 加载器图标资源路径（对应 `crates/silex-app/assets/icons/loader-neoforge.svg`）。
pub(crate) const LOADER_NEOFORGE_PATH: &str = "icons/loader-neoforge.svg";
/// Forge 加载器图标资源路径（对应 `crates/silex-app/assets/icons/loader-forge.svg`）。
pub(crate) const LOADER_FORGE_PATH: &str = "icons/loader-forge.svg";
/// OptiFine 加载器图标资源路径（对应 `crates/silex-app/assets/icons/loader-optifine.svg`）。
pub(crate) const LOADER_OPTIFINE_PATH: &str = "icons/loader-optifine.svg";

/// 原创 20x20 燧石晶体 SVG（1:1 复刻冻结原型 `DesignPrototype/src/components/topHeader.ts`）。
const SILEX_LOGO_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 24 24" fill="none"><path d="M12 2L20 7.5L17 19.5L12 22L7 19.5L4 7.5L12 2Z" stroke="currentColor" stroke-width="1.8" fill="currentColor" fill-opacity="0.16"/><path d="M12 2V22M4 7.5L12 12L20 7.5" stroke="currentColor" stroke-width="1.5" stroke-opacity="0.8"/></svg>"#;

const CUSTOM_ASSETS: &[(&str, &[u8])] = &[
    (SILEX_LOGO_PATH, SILEX_LOGO_SVG),
    (
        LOADER_FABRIC_PATH,
        include_bytes!("../assets/icons/loader-fabric.svg"),
    ),
    (
        LOADER_NEOFORGE_PATH,
        include_bytes!("../assets/icons/loader-neoforge.svg"),
    ),
    (
        LOADER_FORGE_PATH,
        include_bytes!("../assets/icons/loader-forge.svg"),
    ),
    (
        LOADER_OPTIFINE_PATH,
        include_bytes!("../assets/icons/loader-optifine.svg"),
    ),
];

/// SilexLauncher 统一资产源。
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SilexAssets;

impl AssetSource for SilexAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = CUSTOM_ASSETS.iter().find(|(p, _)| *p == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        gpui_kit::assets::AllAssets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut entries = gpui_kit::assets::AllAssets.list(path)?;
        for (asset_path, _) in CUSTOM_ASSETS {
            if asset_path.starts_with(path) && !entries.iter().any(|e| e.as_ref() == *asset_path) {
                entries.push(SharedString::from(*asset_path));
            }
        }
        Ok(entries)
    }
}
