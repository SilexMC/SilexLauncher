//! SilexLauncher 主题模式与 8 种预设强调色板（1:1 对齐冻结原型 `palettes.ts`）。

use gpui_kit::{Hsla, Rgba, WindowAppearance, rgb};
use silex_core::config::{ThemeModeConfig, WindowBackdropConfig};

/// 启动器界面明暗模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SilexThemeMode {
    /// 深黑曜石板岩暗色模式（默认）。
    #[default]
    Dark,
    /// 亮色矿石模式。
    Light,
}

impl SilexThemeMode {
    /// 是否为暗色模式。
    #[allow(dead_code)]
    pub(crate) const fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    /// 切换明暗模式。
    #[allow(dead_code)]
    pub(crate) const fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    /// 转换为 `gpui-kit` 内部主题模式。
    pub(crate) const fn to_gpui_mode(self) -> gpui_kit::component::ThemeMode {
        match self {
            Self::Dark => gpui_kit::component::ThemeMode::Dark,
            Self::Light => gpui_kit::component::ThemeMode::Light,
        }
    }

    /// 从持久化配置模型转换。
    pub(crate) const fn from_config(cfg: ThemeModeConfig) -> Self {
        match cfg {
            ThemeModeConfig::Dark => Self::Dark,
            ThemeModeConfig::Light => Self::Light,
        }
    }

    /// 转换为持久化配置模型。
    pub(crate) const fn to_config(self) -> ThemeModeConfig {
        match self {
            Self::Dark => ThemeModeConfig::Dark,
            Self::Light => ThemeModeConfig::Light,
        }
    }

    /// 从操作系统窗口外观解析明暗模式。
    pub(crate) const fn from_window_appearance(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::Dark,
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::Light,
        }
    }
}

/// 窗口级系统毛玻璃材质模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum WindowBackdropMode {
    /// 关闭（纯色不透明窗口）。
    #[default]
    Opaque,
    /// 系统模糊毛玻璃（Blur / Acrylic）。
    Blurred,
    /// Windows 11 Mica 云母材质。
    Mica,
    /// Windows 11 Mica Alt 标签页云母材质。
    MicaAlt,
}

/// 全部可选窗口材质顺序表。
pub(crate) const ALL_BACKDROPS: [WindowBackdropMode; 4] = [
    WindowBackdropMode::Opaque,
    WindowBackdropMode::Blurred,
    WindowBackdropMode::Mica,
    WindowBackdropMode::MicaAlt,
];

impl WindowBackdropMode {
    /// 返回全部可选材质列表。
    pub(crate) const fn all() -> &'static [Self] {
        &ALL_BACKDROPS
    }

    /// 是否启用了半透明系统材质。
    pub(crate) const fn is_translucent(self) -> bool {
        !matches!(self, Self::Opaque)
    }

    /// 转换为 GPUI `WindowBackgroundAppearance`。
    pub(crate) const fn to_gpui(self) -> gpui_kit::WindowBackgroundAppearance {
        match self {
            Self::Opaque => gpui_kit::WindowBackgroundAppearance::Opaque,
            Self::Blurred => gpui_kit::WindowBackgroundAppearance::Blurred,
            Self::Mica => gpui_kit::WindowBackgroundAppearance::MicaBackdrop,
            Self::MicaAlt => gpui_kit::WindowBackgroundAppearance::MicaAltBackdrop,
        }
    }

    /// 从持久化配置模型转换。
    pub(crate) const fn from_config(cfg: WindowBackdropConfig) -> Self {
        match cfg {
            WindowBackdropConfig::Opaque => Self::Opaque,
            WindowBackdropConfig::Blurred => Self::Blurred,
            WindowBackdropConfig::Mica => Self::Mica,
            WindowBackdropConfig::MicaAlt => Self::MicaAlt,
        }
    }

    /// 转换为持久化配置模型。
    pub(crate) const fn to_config(self) -> WindowBackdropConfig {
        match self {
            Self::Opaque => WindowBackdropConfig::Opaque,
            Self::Blurred => WindowBackdropConfig::Blurred,
            Self::Mica => WindowBackdropConfig::Mica,
            Self::MicaAlt => WindowBackdropConfig::MicaAlt,
        }
    }

    /// 返回对应 `locales/*.yml` 字典键名。
    pub(crate) const fn i18n_key(self) -> &'static str {
        match self {
            Self::Opaque => "settings.theme_backdrop_opaque",
            Self::Blurred => "settings.theme_backdrop_blurred",
            Self::Mica => "settings.theme_backdrop_mica",
            Self::MicaAlt => "settings.theme_backdrop_mica_alt",
        }
    }
}

/// 8 种内置强调色预设标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AccentId {
    /// 燧石青碧。
    Teal,
    /// 矿石天蓝（默认招牌强调色）。
    #[default]
    Sky,
    /// 绿宝石。
    Emerald,
    /// 深岩靛蓝。
    Indigo,
    /// 紫水晶。
    Violet,
    /// 燧石火光。
    Amber,
    /// 红石熔岩。
    Orange,
    /// 绯红岩。
    Rose,
}

/// 全部 8 种强调色预设顺序表。
pub(crate) const ALL_ACCENTS: [AccentId; 8] = [
    AccentId::Teal,
    AccentId::Sky,
    AccentId::Emerald,
    AccentId::Indigo,
    AccentId::Violet,
    AccentId::Amber,
    AccentId::Orange,
    AccentId::Rose,
];

impl AccentId {
    /// 返回全部预设列表。
    #[allow(dead_code)]
    pub(crate) const fn all() -> &'static [Self] {
        &ALL_ACCENTS
    }

    /// 返回持久化与配置使用的短标识符。
    #[allow(dead_code)]
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Teal => "teal",
            Self::Sky => "sky",
            Self::Emerald => "emerald",
            Self::Indigo => "indigo",
            Self::Violet => "violet",
            Self::Amber => "amber",
            Self::Orange => "orange",
            Self::Rose => "rose",
        }
    }

    /// 按短标识符解析强调色，未知值回落至默认 [`AccentId::Sky`]。
    #[allow(dead_code)]
    pub(crate) fn from_id(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "teal" => Self::Teal,
            "sky" => Self::Sky,
            "emerald" => Self::Emerald,
            "indigo" => Self::Indigo,
            "violet" => Self::Violet,
            "amber" => Self::Amber,
            "orange" => Self::Orange,
            "rose" => Self::Rose,
            _ => Self::Sky,
        }
    }

    /// 返回对应 `locales/*.yml` 字典键名。
    #[allow(dead_code)]
    pub(crate) const fn i18n_key(self) -> &'static str {
        match self {
            Self::Teal => "theme.accent.teal",
            Self::Sky => "theme.accent.sky",
            Self::Emerald => "theme.accent.emerald",
            Self::Indigo => "theme.accent.indigo",
            Self::Violet => "theme.accent.violet",
            Self::Amber => "theme.accent.amber",
            Self::Orange => "theme.accent.orange",
            Self::Rose => "theme.accent.rose",
        }
    }

    /// 生成完整的强调色色板。
    pub(crate) fn palette(self) -> AccentPalette {
        match self {
            Self::Teal => AccentPalette {
                id: self,
                main: hex(0x14B8A6),
                hover: hex(0x0D9488),
                active: hex(0x0F766E),
                soft: rgba_u8(20, 184, 166, 0.17),
                glow: rgba_u8(20, 184, 166, 0.34),
                fg: hex(0xFFFFFF),
            },
            Self::Sky => AccentPalette {
                id: self,
                main: hex(0x0EA5E9),
                hover: hex(0x0284C7),
                active: hex(0x0369A1),
                soft: rgba_u8(14, 165, 233, 0.18),
                glow: rgba_u8(14, 165, 233, 0.34),
                fg: hex(0xFFFFFF),
            },
            Self::Emerald => AccentPalette {
                id: self,
                main: hex(0x10B981),
                hover: hex(0x059669),
                active: hex(0x047857),
                soft: rgba_u8(16, 185, 129, 0.18),
                glow: rgba_u8(16, 185, 129, 0.34),
                fg: hex(0xFFFFFF),
            },
            Self::Indigo => AccentPalette {
                id: self,
                main: hex(0x6366F1),
                hover: hex(0x4F46E5),
                active: hex(0x4338CA),
                soft: rgba_u8(99, 102, 241, 0.20),
                glow: rgba_u8(99, 102, 241, 0.36),
                fg: hex(0xFFFFFF),
            },
            Self::Violet => AccentPalette {
                id: self,
                main: hex(0x8B5CF6),
                hover: hex(0x7C3AED),
                active: hex(0x6D28D9),
                soft: rgba_u8(139, 92, 246, 0.20),
                glow: rgba_u8(139, 92, 246, 0.36),
                fg: hex(0xFFFFFF),
            },
            Self::Amber => AccentPalette {
                id: self,
                main: hex(0xF59E0B),
                hover: hex(0xD97706),
                active: hex(0xB45309),
                soft: rgba_u8(245, 158, 11, 0.18),
                glow: rgba_u8(245, 158, 11, 0.34),
                fg: hex(0xFFFFFF),
            },
            Self::Orange => AccentPalette {
                id: self,
                main: hex(0xF97316),
                hover: hex(0xEA580C),
                active: hex(0xC2410C),
                soft: rgba_u8(249, 115, 22, 0.18),
                glow: rgba_u8(249, 115, 22, 0.34),
                fg: hex(0xFFFFFF),
            },
            Self::Rose => AccentPalette {
                id: self,
                main: hex(0xF43F5E),
                hover: hex(0xE11D48),
                active: hex(0xBE123C),
                soft: rgba_u8(244, 63, 94, 0.18),
                glow: rgba_u8(244, 63, 94, 0.34),
                fg: hex(0xFFFFFF),
            },
        }
    }
}

/// 单个强调色预设解析后的 GPUI 色彩组。
#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(dead_code)]
pub(crate) struct AccentPalette {
    /// 预设标识。
    pub(crate) id: AccentId,
    /// 主强调色。
    pub(crate) main: Hsla,
    /// 悬停态强调色。
    pub(crate) hover: Hsla,
    /// 按压态强调色。
    pub(crate) active: Hsla,
    /// 浅色透明底（用于徽章与选中行底色）。
    pub(crate) soft: Hsla,
    /// 柔和微光色（用于主按钮投影或高亮描边）。
    pub(crate) glow: Hsla,
    /// 强调色上的前景文字色。
    pub(crate) fg: Hsla,
}

/// 将 24 位 RGB 十六进制色值转为 GPUI [`Hsla`]。
#[inline]
pub(crate) fn hex(value: u32) -> Hsla {
    Hsla::from(rgb(value))
}

/// 将 8 位 RGBA 分量与 `[0.0, 1.0]` 透明度转为 GPUI [`Hsla`]。
#[inline]
pub(crate) fn rgba_u8(r: u8, g: u8, b: u8, a: f32) -> Hsla {
    Hsla::from(Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: a.clamp(0.0, 1.0),
    })
}
