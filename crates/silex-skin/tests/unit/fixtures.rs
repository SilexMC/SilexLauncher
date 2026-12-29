//! 单元测试公共纹理夹具。

use crate::error::SkinError;
use crate::texture::{CapeTexture, SkinTexture};

pub(crate) fn test_skin(slim_accent: bool) -> Result<SkinTexture, SkinError> {
    let mut px = vec![0_u8; 64 * 64 * 4];
    let fill = |buf: &mut [u8], x0: u32, y0: u32, w: u32, h: u32, c: [u8; 4]| {
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                let i = ((y * 64 + x) * 4) as usize;
                buf[i..i + 4].copy_from_slice(&c);
            }
        }
    };
    let skin = [184, 134, 102, 255];
    let shirt = if slim_accent {
        [92, 166, 98, 255]
    } else {
        [34, 148, 164, 255]
    };
    let pants = [58, 52, 138, 255];
    // 头部 / 躯干 / 手臂 / 腿部基础不透明色块
    fill(&mut px, 0, 0, 32, 16, skin);
    fill(&mut px, 16, 16, 24, 16, shirt);
    fill(&mut px, 40, 16, 16, 16, skin);
    fill(&mut px, 32, 48, 16, 16, skin);
    fill(&mut px, 0, 16, 16, 16, pants);
    fill(&mut px, 16, 48, 16, 16, pants);
    // 头部外层添加实色头发与半透明护目镜（验证 3D 外层体素化与 Pass 2 半透明分离）
    fill(&mut px, 32, 0, 32, 8, [70, 48, 30, 255]);
    fill(&mut px, 40, 8, 8, 2, [110, 220, 235, 160]);
    SkinTexture::from_rgba(64, 64, px)
}

pub(crate) fn test_cape() -> Result<CapeTexture, SkinError> {
    let mut px = vec![0_u8; 64 * 32 * 4];
    for y in 0..17 {
        for x in 0..22 {
            let i = ((y * 64 + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&[28, 168, 152, 255]);
        }
    }
    CapeTexture::from_rgba(64, 32, px)
}
