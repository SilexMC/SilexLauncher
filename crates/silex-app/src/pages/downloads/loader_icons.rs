//! 四大 Mod Loader 锐利像素风图标组件（Fabric 羊皮卷 / NeoForge 狐狸头 / Forge 铁砧 / OptiFine 镜片）。
//!
//! 沿用纯 GPUI `div` 像素网格方案，在任意 DPI 下保持无抗锯齿锐利边缘与原生多色表现。

use gpui_kit::{IntoElement, ParentElement, Styled, div, px};
use silex_core::instance::LoaderKind;

use crate::theme::palettes::hex;

/// 渲染指定 Mod Loader 的 8x8 像素风图标。
pub(crate) fn render_loader_icon(kind: LoaderKind, size_px: f32) -> impl IntoElement + use<> {
    let grid = match kind {
        LoaderKind::Fabric => fabric_grid(),
        LoaderKind::NeoForge => neoforge_grid(),
        LoaderKind::Forge => forge_grid(),
        LoaderKind::OptiFine => optifine_grid(),
        LoaderKind::Vanilla => forge_grid(),
    };
    let cell = size_px / 8.0;
    div()
        .w(px(size_px))
        .h(px(size_px))
        .flex()
        .flex_col()
        .flex_shrink_0()
        .children(grid.into_iter().map(|row| {
            div()
                .w(px(size_px))
                .h(px(cell))
                .flex()
                .flex_row()
                .children(row.into_iter().map(|color| {
                    let el = div().w(px(cell)).h(px(cell));
                    if let Some(c) = color {
                        el.bg(hex(c))
                    } else {
                        el
                    }
                }))
        }))
}

const N: Option<u32> = None;

/// Fabric 暖色斜向羊皮卷轴像素图。
fn fabric_grid() -> [[Option<u32>; 8]; 8] {
    let a = Some(0xC5B896); // 阴影米黄
    let b = Some(0xE8DFC5); // 卷纸亮面
    let c = Some(0x8C7E5E); // 文字横纹/卷轴暗边
    let d = Some(0xF5EFE0); // 高光
    [
        [N, N, N, N, a, c, N, N],
        [N, N, N, d, b, b, c, N],
        [N, N, d, b, c, b, a, N],
        [N, d, b, c, b, a, N, N],
        [a, b, b, b, a, c, N, N],
        [c, b, c, a, N, N, N, N],
        [N, c, a, N, N, N, N, N],
        [N, N, N, N, N, N, N, N],
    ]
}

/// NeoForge 橙白狐狸头像像素图。
fn neoforge_grid() -> [[Option<u32>; 8]; 8] {
    let o = Some(0xD96B27); // 主橙色
    let l = Some(0xEA8A3E); // 亮橙色
    let w = Some(0xF1F5F9); // 白色毛发
    let d = Some(0x1E293B); // 深色耳朵/鼻尖
    let e = Some(0x0F172A); // 眼睛
    [
        [d, o, N, N, N, N, o, d],
        [o, l, o, o, o, o, l, o],
        [o, l, l, l, l, l, l, o],
        [o, e, w, l, l, w, e, o],
        [w, w, w, l, l, w, w, w],
        [w, w, w, d, d, w, w, w],
        [N, w, w, w, w, w, w, N],
        [N, N, w, w, w, w, N, N],
    ]
}

/// Forge 经典深灰钢铁铁砧像素图。
fn forge_grid() -> [[Option<u32>; 8]; 8] {
    let s = Some(0xCBD5E1); // 亮钢高光
    let m = Some(0x64748B); // 中灰主体
    let d = Some(0x334155); // 深灰暗部
    [
        [N, N, N, N, N, N, N, N],
        [s, s, s, s, s, s, s, s],
        [d, m, m, m, m, m, m, d],
        [N, d, d, m, m, d, d, N],
        [N, N, N, m, m, N, N, N],
        [N, N, m, m, m, m, N, N],
        [N, d, m, m, m, m, d, N],
        [N, d, d, d, d, d, d, N],
    ]
}

/// OptiFine 红白光学徽标像素图。
fn optifine_grid() -> [[Option<u32>; 8]; 8] {
    let r = Some(0x991B1B); // 深红底
    let b = Some(0xDC2626); // 亮红边
    let w = Some(0xF8FAFC); // 白色镜环
    [
        [N, b, b, b, b, b, b, N],
        [b, r, w, w, r, w, r, b],
        [b, w, r, r, w, w, r, b],
        [b, w, r, r, w, r, r, b],
        [b, w, r, r, w, w, r, b],
        [b, r, w, w, r, r, r, b],
        [N, b, r, r, r, r, b, N],
        [N, N, N, N, N, N, N, N],
    ]
}
