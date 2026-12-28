//! 应用运行时图标与自定义矢量资产源加载测试。

use gpui_kit::AssetSource as _;
use gpui_kit::assets::IconName;
use silex_app::test_support::infra::{CUSTOM_ASSETS, SilexAssets};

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
