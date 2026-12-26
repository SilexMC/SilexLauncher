//! 应用运行时图标与矢量资产源（`SilexAssets`）。
//!
//! 组合内嵌的 `assets/` 静态资源（启动器徽标与四大 Mod Loader 图标）及
//! `gpui_kit::assets::AllAssets` 全量图标库，避免精简资产包缺失 Lucide 图标报错。

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

/// Silex 启动器徽标资源路径（对应 `crates/silex-app/assets/icons/silex-logo.svg`）。
pub(crate) const SILEX_LOGO_PATH: &str = "icons/silex-logo.svg";

/// Fabric 加载器图标资源路径（对应 `crates/silex-app/assets/icons/loader-fabric.svg`）。
pub(crate) const LOADER_FABRIC_PATH: &str = "icons/loader-fabric.svg";
/// NeoForge 加载器图标资源路径（对应 `crates/silex-app/assets/icons/loader-neoforge.svg`）。
pub(crate) const LOADER_NEOFORGE_PATH: &str = "icons/loader-neoforge.svg";
/// Forge 加载器图标资源路径（对应 `crates/silex-app/assets/icons/loader-forge.svg`）。
pub(crate) const LOADER_FORGE_PATH: &str = "icons/loader-forge.svg";
/// OptiFine 加载器图标资源路径（对应 `crates/silex-app/assets/icons/loader-optifine.svg`）。
pub(crate) const LOADER_OPTIFINE_PATH: &str = "icons/loader-optifine.svg";

/// 像素方块图标资源路径。
pub(crate) const BLOCK_GRASS_PATH: &str = "icons/block-grass.svg";
/// 命令方块图标资源路径。
pub(crate) const BLOCK_COMMAND_PATH: &str = "icons/block-command.svg";
/// 石头方块图标资源路径。
pub(crate) const BLOCK_STONE_PATH: &str = "icons/block-stone.svg";
/// 黑曜石方块图标资源路径。
pub(crate) const BLOCK_OBSIDIAN_PATH: &str = "icons/block-obsidian.svg";
/// 钻石矿石图标资源路径。
pub(crate) const BLOCK_DIAMOND_PATH: &str = "icons/block-diamond.svg";
/// 铁矿石图标资源路径。
pub(crate) const BLOCK_IRON_PATH: &str = "icons/block-iron.svg";

/// 玩家像素头像资源路径（Steve）。
pub(crate) const AVATAR_STEVE_PATH: &str = "icons/avatar-steve.svg";
/// 玩家像素头像资源路径（Alex）。
pub(crate) const AVATAR_ALEX_PATH: &str = "icons/avatar-alex.svg";
/// 玩家像素头像资源路径（Yggdrasil）。
pub(crate) const AVATAR_YGG_PATH: &str = "icons/avatar-ygg.svg";

const CUSTOM_ASSETS: &[(&str, &[u8])] = &[
    (
        SILEX_LOGO_PATH,
        include_bytes!("../assets/icons/silex-logo.svg"),
    ),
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
    (
        BLOCK_GRASS_PATH,
        include_bytes!("../assets/icons/block-grass.svg"),
    ),
    (
        BLOCK_COMMAND_PATH,
        include_bytes!("../assets/icons/block-command.svg"),
    ),
    (
        BLOCK_STONE_PATH,
        include_bytes!("../assets/icons/block-stone.svg"),
    ),
    (
        BLOCK_OBSIDIAN_PATH,
        include_bytes!("../assets/icons/block-obsidian.svg"),
    ),
    (
        BLOCK_DIAMOND_PATH,
        include_bytes!("../assets/icons/block-diamond.svg"),
    ),
    (
        BLOCK_IRON_PATH,
        include_bytes!("../assets/icons/block-iron.svg"),
    ),
    (
        AVATAR_STEVE_PATH,
        include_bytes!("../assets/icons/avatar-steve.svg"),
    ),
    (
        AVATAR_ALEX_PATH,
        include_bytes!("../assets/icons/avatar-alex.svg"),
    ),
    (
        AVATAR_YGG_PATH,
        include_bytes!("../assets/icons/avatar-ygg.svg"),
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
