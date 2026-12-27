//! 应用运行时图标与矢量资产源（`SilexAssets`）。
//!
//! 组合三层静态资源，彻底避免引入 `gpui_kit::assets::AllAssets`（1,830 个全量图标）：
//! 1. 项目自定义 SVG（启动器徽标、Mod Loader 图标、像素方块与头像）；
//! 2. 通过 `gpui_kit::assets::icon_assets!` 精确按需打包的应用业务 Lucide 图标；
//! 3. `gpui_kit::assets::Assets`（`gpui-component` 内置组件所需的小型默认图标集）。

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

gpui_kit::assets::icon_assets!(
    SilexLucideAssets,
    [
        ArrowLeft,
        ArrowLeftRight,
        ArrowUpDown,
        BookOpen,
        Box,
        Boxes,
        Check,
        ChevronDown,
        ChevronRight,
        ChevronUp,
        CircleAlert,
        CircleCheck,
        Close,
        Coffee,
        Copy,
        Database,
        Download,
        Eye,
        EyeOff,
        FolderOpen,
        Globe,
        Image,
        Info,
        Languages,
        Minus,
        Package,
        Palette,
        Play,
        Plus,
        Puzzle,
        RefreshCw,
        Search,
        Settings,
        SlidersHorizontal,
        Sparkles,
        Square,
        Terminal,
        Trash,
        TriangleAlert,
        Upload,
        User,
        WindowRestore,
        X,
    ]
);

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
        if let Some(bytes) = SilexLucideAssets.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut entries = gpui_kit::assets::Assets.list(path)?;
        entries.extend(SilexLucideAssets.list(path)?);
        for (asset_path, _) in CUSTOM_ASSETS {
            if asset_path.starts_with(path) {
                entries.push(SharedString::from(*asset_path));
            }
        }
        entries.sort();
        entries.dedup();
        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::AssetSource as _;
    use gpui_kit::assets::IconName;

    use super::{CUSTOM_ASSETS, SilexAssets};

    #[test]
    fn loads_all_custom_and_selected_lucide_icons() {
        for (path, _) in CUSTOM_ASSETS {
            let loaded = SilexAssets.load(path);
            assert!(
                matches!(loaded, Ok(Some(ref bytes)) if !bytes.is_empty()),
                "custom asset {path} should load non-empty bytes"
            );
        }

        let used_icons = [
            IconName::ArrowLeft,
            IconName::ArrowLeftRight,
            IconName::ArrowUpDown,
            IconName::BookOpen,
            IconName::Box,
            IconName::Boxes,
            IconName::Check,
            IconName::ChevronDown,
            IconName::ChevronRight,
            IconName::ChevronUp,
            IconName::CircleAlert,
            IconName::CircleCheck,
            IconName::Close,
            IconName::Coffee,
            IconName::Copy,
            IconName::Database,
            IconName::Download,
            IconName::Eye,
            IconName::EyeOff,
            IconName::FolderOpen,
            IconName::Globe,
            IconName::Image,
            IconName::Info,
            IconName::Languages,
            IconName::Minus,
            IconName::Package,
            IconName::Palette,
            IconName::Play,
            IconName::Plus,
            IconName::Puzzle,
            IconName::RefreshCw,
            IconName::Search,
            IconName::Settings,
            IconName::SlidersHorizontal,
            IconName::Sparkles,
            IconName::Square,
            IconName::Terminal,
            IconName::Trash,
            IconName::TriangleAlert,
            IconName::Upload,
            IconName::User,
            IconName::WindowRestore,
            IconName::X,
        ];

        for icon in used_icons {
            let path = icon.path();
            let loaded = SilexAssets.load(path.as_ref());
            assert!(
                matches!(loaded, Ok(Some(ref bytes)) if !bytes.is_empty()),
                "lucide icon {path} should load non-empty bytes"
            );
        }
    }
}
