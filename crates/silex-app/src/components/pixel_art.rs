//! 零依赖 8x8 锐利像素画积木（`PixelBlock` 与 `PixelAvatar`）。
//!
//! 使用纯 GPUI `div` 8x8 网格渲染，1:1 还原冻结原型 `DesignPrototype/src/lib/dom.ts`
//! 中的实例方块图标与玩家像素头像质感。

#![allow(dead_code)]

use gpui_kit::{
    App, IntoElement, ParentElement, Pixels, RenderOnce, SharedString, Styled, Window, div, px,
};

use crate::theme::LayoutTokens;
use crate::theme::palettes::hex;

/// 8x8 像素风 Minecraft 实例方块类型。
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

    fn grid(self) -> [[u32; 8]; 8] {
        match self {
            Self::Grass => grass_grid(),
            Self::Command => command_grid(),
            Self::Stone => stone_grid(),
            Self::Obsidian => obsidian_grid(),
            Self::Diamond => diamond_grid(),
            Self::Iron => iron_grid(),
        }
    }
}

/// 8x8 像素风实例方块图标组件。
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
        render_pixel_grid(self.kind.grid(), self.size_px, self.radius)
    }
}

/// 8x8 像素风玩家头像组件（按种子确定性匹配 Steve / Alex / Yggdrasil 色板）。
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
        let grid = avatar_grid(self.seed.as_ref());
        render_pixel_grid(grid, self.size_px, self.radius)
    }
}

/// 将 8x8 RGB 颜色矩阵渲染为锐利无抗锯齿边缘的 GPUI `div` 网格。
fn render_pixel_grid(grid: [[u32; 8]; 8], size_px: f32, radius: Pixels) -> impl IntoElement {
    let cell = size_px / 8.0;
    div()
        .w(px(size_px))
        .h(px(size_px))
        .flex()
        .flex_col()
        .flex_shrink_0()
        .rounded(radius)
        .overflow_hidden()
        .children(grid.into_iter().map(|row| {
            div().w(px(size_px)).h(px(cell)).flex().flex_row().children(
                row.into_iter()
                    .map(|color| div().w(px(cell)).h(px(cell)).bg(hex(color))),
            )
        }))
}

#[derive(Clone, Copy)]
struct AvatarPalette {
    hair: u32,
    skin: u32,
    eye: u32,
    white: u32,
    mouth: u32,
}

fn avatar_palette(seed: &str) -> AvatarPalette {
    const STEVE: AvatarPalette = AvatarPalette {
        hair: 0x2E1D14,
        skin: 0xC69574,
        eye: 0x3B4CCA,
        white: 0xFFFFFF,
        mouth: 0x8B5A3C,
    };
    const ALEX: AvatarPalette = AvatarPalette {
        hair: 0xC46A2B,
        skin: 0xF0C3A2,
        eye: 0x3B8C3B,
        white: 0xFFFFFF,
        mouth: 0xC98A6B,
    };
    const YGG: AvatarPalette = AvatarPalette {
        hair: 0x1E293B,
        skin: 0xE6BE9A,
        eye: 0x0EA5E9,
        white: 0xFFFFFF,
        mouth: 0xA16B4D,
    };

    let lower = seed.trim().to_ascii_lowercase();
    match lower.as_str() {
        "steve" => STEVE,
        "alex" => ALEX,
        "ygg" | "yggdrasil" => YGG,
        _ => match fnv1a_hash(&lower) % 3 {
            0 => STEVE,
            1 => ALEX,
            _ => YGG,
        },
    }
}

fn avatar_grid(seed: &str) -> [[u32; 8]; 8] {
    let p = avatar_palette(seed);
    let mut g = [[p.skin; 8]; 8];
    g[0] = [p.hair; 8];
    g[1] = [p.hair; 8];
    g[2][0] = p.hair;
    g[2][7] = p.hair;
    g[4][1] = p.white;
    g[4][2] = p.eye;
    g[4][5] = p.eye;
    g[4][6] = p.white;
    g[5][3] = p.mouth;
    g[5][4] = p.mouth;
    g[6][2] = p.mouth;
    g[6][3] = p.mouth;
    g[6][4] = p.mouth;
    g[6][5] = p.mouth;
    g
}

fn grass_grid() -> [[u32; 8]; 8] {
    let mut g = [[0x8B5A2B; 8]; 8];
    fill_rect(&mut g, 0, 0, 8, 3, 0x4CAF50);
    fill_rect(&mut g, 1, 3, 2, 1, 0x4CAF50);
    fill_rect(&mut g, 5, 3, 2, 1, 0x4CAF50);
    g[5][2] = 0x6D4520;
    g[6][6] = 0x6D4520;
    g
}

fn command_grid() -> [[u32; 8]; 8] {
    let mut g = [[0xC9845B; 8]; 8];
    fill_rect(&mut g, 1, 1, 6, 6, 0xA86642);
    fill_rect(&mut g, 2, 2, 4, 4, 0x2D3138);
    fill_rect(&mut g, 3, 3, 2, 2, 0x4ADE80);
    g
}

fn stone_grid() -> [[u32; 8]; 8] {
    let mut g = [[0x7C828A; 8]; 8];
    fill_rect(&mut g, 1, 1, 2, 2, 0x9CA3AF);
    fill_rect(&mut g, 4, 4, 3, 2, 0x646A72);
    fill_rect(&mut g, 1, 5, 2, 2, 0x5B6169);
    g
}

fn obsidian_grid() -> [[u32; 8]; 8] {
    let mut g = [[0x1E1530; 8]; 8];
    fill_rect(&mut g, 1, 1, 2, 2, 0x3B2663);
    fill_rect(&mut g, 5, 2, 2, 3, 0x2E1D4F);
    fill_rect(&mut g, 2, 5, 3, 2, 0x4C3180);
    g
}

fn diamond_grid() -> [[u32; 8]; 8] {
    let mut g = stone_grid();
    fill_rect(&mut g, 1, 2, 2, 1, 0x22D3EE);
    fill_rect(&mut g, 5, 1, 2, 2, 0x38BDF8);
    fill_rect(&mut g, 2, 5, 2, 2, 0x22D3EE);
    g[4][5] = 0x67E8F9;
    g
}

fn iron_grid() -> [[u32; 8]; 8] {
    let mut g = stone_grid();
    fill_rect(&mut g, 1, 2, 2, 1, 0xD6B49A);
    fill_rect(&mut g, 5, 2, 2, 2, 0xC49A7C);
    fill_rect(&mut g, 2, 5, 2, 1, 0xE2C4AB);
    g[5][5] = 0xC49A7C;
    g
}

fn fill_rect(grid: &mut [[u32; 8]; 8], x: usize, y: usize, w: usize, h: usize, color: u32) {
    let max_y = (y + h).min(8);
    let max_x = (x + w).min(8);
    for row in &mut grid[y..max_y] {
        for cell in &mut row[x..max_x] {
            *cell = color;
        }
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
