//! SVG 像素风方块图标与玩家头像组件（`PixelBlock` 与 `PixelAvatar`）。
//!
//! 统一通过 `assets/icons/*.svg` 静态矢量资源渲染，对齐冻结原型
//! `DesignPrototype/src/lib/dom.ts` 中的实例方块图标与玩家像素头像。

#![allow(dead_code)]

use gpui_kit::{
    App, IntoElement, ObjectFit, Pixels, RenderOnce, SharedString, Styled, StyledImage as _,
    Window, img, px,
};

use crate::infra::assets::{
    AVATAR_ALEX_PATH, AVATAR_STEVE_PATH, AVATAR_YGG_PATH, BLOCK_COMMAND_PATH, BLOCK_DIAMOND_PATH,
    BLOCK_GRASS_PATH, BLOCK_IRON_PATH, BLOCK_OBSIDIAN_PATH, BLOCK_STONE_PATH,
};
use crate::ui::theme::LayoutTokens;

/// 像素风 Minecraft 实例方块类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(dead_code)]
pub(crate) enum PixelBlockKind {
    /// 草方块（原版 / 生存实例）。
    #[default]
    Grass,
    /// 命令方块（模组 / 技术向实例）。
    Command,
    /// 圆石 / 石头方块。
    Stone,
    /// 黑曜石方块。
    Obsidian,
    /// 钻石矿石方块。
    Diamond,
    /// 铁矿石方块。
    Iron,
}

#[allow(dead_code)]
impl PixelBlockKind {
    /// 全部内置像素方块类型（按展示顺序）。
    pub(crate) const ALL: [Self; 6] = [
        Self::Grass,
        Self::Command,
        Self::Stone,
        Self::Obsidian,
        Self::Diamond,
        Self::Iron,
    ];

    /// 持久化到 `manifest.icon_path` 的内置标识名。
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Grass => "grass",
            Self::Command => "command",
            Self::Stone => "stone",
            Self::Obsidian => "obsidian",
            Self::Diamond => "diamond",
            Self::Iron => "iron",
        }
    }

    /// 从 `builtin:<id>` 字符串解析内置方块类型。
    pub(crate) fn from_builtin_path(path: &std::path::Path) -> Option<Self> {
        let s = path.to_str()?;
        let id = s.strip_prefix("builtin:")?;
        match id {
            "grass" => Some(Self::Grass),
            "command" => Some(Self::Command),
            "stone" => Some(Self::Stone),
            "obsidian" => Some(Self::Obsidian),
            "diamond" => Some(Self::Diamond),
            "iron" => Some(Self::Iron),
            _ => None,
        }
    }

    /// 根据任意种子字符串确定性映射到一种方块类型。
    pub(crate) fn from_seed(seed: &str) -> Self {
        let trimmed = seed.trim();
        if trimmed.is_empty() {
            return Self::Grass;
        }
        match fnv1a_hash(trimmed) % 6 {
            0 => Self::Grass,
            1 => Self::Command,
            2 => Self::Stone,
            3 => Self::Obsidian,
            4 => Self::Diamond,
            _ => Self::Iron,
        }
    }

    /// 对应的内嵌 SVG 资源路径。
    pub(crate) fn asset_path(self) -> &'static str {
        match self {
            Self::Grass => BLOCK_GRASS_PATH,
            Self::Command => BLOCK_COMMAND_PATH,
            Self::Stone => BLOCK_STONE_PATH,
            Self::Obsidian => BLOCK_OBSIDIAN_PATH,
            Self::Diamond => BLOCK_DIAMOND_PATH,
            Self::Iron => BLOCK_IRON_PATH,
        }
    }
}

/// 像素风实例方块图标组件（SVG 渲染）。
#[derive(IntoElement)]
#[allow(dead_code)]
pub(crate) struct PixelBlock {
    kind: PixelBlockKind,
    size_px: f32,
    radius: Pixels,
}

#[allow(dead_code)]
impl PixelBlock {
    /// 构造指定类型与边长（px）的像素方块。
    pub(crate) fn new(kind: PixelBlockKind, size_px: f32) -> Self {
        Self {
            kind,
            size_px: size_px.max(8.0),
            radius: LayoutTokens::radius_xs(),
        }
    }

    /// 自定义外框圆角（默认 6px）。
    pub(crate) fn rounded(mut self, radius: Pixels) -> Self {
        self.radius = radius;
        self
    }
}

impl RenderOnce for PixelBlock {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        img(self.kind.asset_path())
            .size(px(self.size_px))
            .rounded(self.radius)
            .object_fit(ObjectFit::Contain)
            .flex_shrink_0()
    }
}

/// 像素风玩家头像组件（SVG 渲染，按种子确定性匹配 Steve / Alex / Yggdrasil）。
#[derive(IntoElement)]
#[allow(dead_code)]
pub(crate) struct PixelAvatar {
    seed: SharedString,
    size_px: f32,
    radius: Pixels,
}

#[allow(dead_code)]
impl PixelAvatar {
    /// 构造指定种子（如用户名或 `"steve"`/`"alex"`/`"ygg"`）与边长（px）的玩家像素头像。
    pub(crate) fn new(seed: impl Into<SharedString>, size_px: f32) -> Self {
        let clamped = size_px.max(8.0);
        let default_radius = px((clamped * 0.25).clamp(4.0, 10.0));
        Self {
            seed: seed.into(),
            size_px: clamped,
            radius: default_radius,
        }
    }

    /// 自定义头像圆角。
    pub(crate) fn rounded(mut self, radius: Pixels) -> Self {
        self.radius = radius;
        self
    }
}

impl RenderOnce for PixelAvatar {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        img(avatar_asset_path(self.seed.as_ref()))
            .size(px(self.size_px))
            .rounded(self.radius)
            .object_fit(ObjectFit::Contain)
            .flex_shrink_0()
    }
}

fn avatar_asset_path(seed: &str) -> &'static str {
    let lower = seed.trim().to_ascii_lowercase();
    match lower.as_str() {
        "steve" => AVATAR_STEVE_PATH,
        "alex" => AVATAR_ALEX_PATH,
        "ygg" | "yggdrasil" => AVATAR_YGG_PATH,
        _ => match fnv1a_hash(&lower) % 3 {
            0 => AVATAR_STEVE_PATH,
            1 => AVATAR_ALEX_PATH,
            _ => AVATAR_YGG_PATH,
        },
    }
}

fn fnv1a_hash(input: &str) -> u64 {
    let mut hash: u64 = 0xCBF2_9CE4_8422_2325;
    for byte in input.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
    }
    hash
}
