//! 1× / 4× RGSS MSAA 样本缓冲解析与直通 BGRA 输出。

/// 将角色样本缓冲与可选 1× 背景层解析写入目标直通 BGRA 字节切片。
///
/// 当 `bg_premul` 为 `None` 时走纯前景快速路径，完全跳过背景层读取与合成。
pub(super) fn resolve_samples_into_bgra(
    out_w: u32,
    out_h: u32,
    msaa_4x: bool,
    color_premul: &[u8],
    bg_premul: Option<&[u8]>,
    dilate_edges: bool,
    out: &mut [u8],
) {
    match bg_premul {
        Some(bg) => resolve_with_backdrop(msaa_4x, color_premul, bg, out),
        None => resolve_foreground_only(msaa_4x, color_premul, out),
    }

    if dilate_edges {
        dilate_transparent_edges(out_w, out_h, out);
    }
}

/// 仅将 1× 背景层（聚光灯与脚底阴影）解析为直通 BGRA 输出字节切片。
pub(super) fn resolve_backdrop_into_bgra(bg_premul: &[u8], out: &mut [u8]) {
    for (bg, dst) in bg_premul
        .as_chunks::<4>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<4>().0.iter_mut())
    {
        if bg[3] == 0 {
            dst[0] = 0;
            dst[1] = 0;
            dst[2] = 0;
            dst[3] = 0;
        } else {
            let (r, g, b, a) = unpremultiply(bg[0], bg[1], bg[2], bg[3]);
            dst[0] = b;
            dst[1] = g;
            dst[2] = r;
            dst[3] = a;
        }
    }
}

/// 纯前景快速解析路径（零背景缓冲读取，适用于背景层独立缓存或无阴影/无聚光灯场景）。
fn resolve_foreground_only(msaa_4x: bool, color_premul: &[u8], out: &mut [u8]) {
    if !msaa_4x {
        for (fg, dst) in color_premul
            .as_chunks::<4>()
            .0
            .iter()
            .zip(out.as_chunks_mut::<4>().0.iter_mut())
        {
            write_foreground_bgra(fg[0], fg[1], fg[2], fg[3], dst);
        }
        return;
    }

    for (samples, dst) in color_premul
        .as_chunks::<16>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<4>().0.iter_mut())
    {
        let fg_a = ((u16::from(samples[3])
            + u16::from(samples[7])
            + u16::from(samples[11])
            + u16::from(samples[15])
            + 2)
            >> 2) as u8;

        if fg_a == 0 {
            dst[0] = 0;
            dst[1] = 0;
            dst[2] = 0;
            dst[3] = 0;
            continue;
        }

        let fg_r = ((u16::from(samples[0])
            + u16::from(samples[4])
            + u16::from(samples[8])
            + u16::from(samples[12])
            + 2)
            >> 2) as u8;
        let fg_g = ((u16::from(samples[1])
            + u16::from(samples[5])
            + u16::from(samples[9])
            + u16::from(samples[13])
            + 2)
            >> 2) as u8;
        let fg_b = ((u16::from(samples[2])
            + u16::from(samples[6])
            + u16::from(samples[10])
            + u16::from(samples[14])
            + 2)
            >> 2) as u8;

        write_foreground_bgra(fg_r, fg_g, fg_b, fg_a, dst);
    }
}

/// 含 1× 背景层的预乘 Src-Over 合成解析路径。
fn resolve_with_backdrop(msaa_4x: bool, color_premul: &[u8], bg_premul: &[u8], out: &mut [u8]) {
    if !msaa_4x {
        for ((fg, bg), dst) in color_premul
            .as_chunks::<4>()
            .0
            .iter()
            .zip(bg_premul.as_chunks::<4>().0.iter())
            .zip(out.as_chunks_mut::<4>().0.iter_mut())
        {
            write_composited_bgra(fg[0], fg[1], fg[2], fg[3], bg, dst);
        }
        return;
    }

    // 4× RGSS MSAA 解析：每个像素 4 个预乘子样本求均值，再与 1× 背景层做预乘 Src-Over 合成
    for ((samples, bg), dst) in color_premul
        .as_chunks::<16>()
        .0
        .iter()
        .zip(bg_premul.as_chunks::<4>().0.iter())
        .zip(out.as_chunks_mut::<4>().0.iter_mut())
    {
        let fg_a = ((u16::from(samples[3])
            + u16::from(samples[7])
            + u16::from(samples[11])
            + u16::from(samples[15])
            + 2)
            >> 2) as u8;

        if fg_a == 0 {
            if bg[3] == 0 {
                dst[0] = 0;
                dst[1] = 0;
                dst[2] = 0;
                dst[3] = 0;
            } else {
                let (r, g, b, a) = unpremultiply(bg[0], bg[1], bg[2], bg[3]);
                dst[0] = b;
                dst[1] = g;
                dst[2] = r;
                dst[3] = a;
            }
            continue;
        }

        let fg_r = ((u16::from(samples[0])
            + u16::from(samples[4])
            + u16::from(samples[8])
            + u16::from(samples[12])
            + 2)
            >> 2) as u8;
        let fg_g = ((u16::from(samples[1])
            + u16::from(samples[5])
            + u16::from(samples[9])
            + u16::from(samples[13])
            + 2)
            >> 2) as u8;
        let fg_b = ((u16::from(samples[2])
            + u16::from(samples[6])
            + u16::from(samples[10])
            + u16::from(samples[14])
            + 2)
            >> 2) as u8;

        if fg_a == 255 {
            dst[0] = fg_b;
            dst[1] = fg_g;
            dst[2] = fg_r;
            dst[3] = 255;
            continue;
        }

        write_composited_bgra(fg_r, fg_g, fg_b, fg_a, bg, dst);
    }
}

/// 透明边缘颜色扩张（Color Bleed / Alpha Padding）：
///
/// 对所有 `alpha == 0` 且紧邻不透明/半透明角色像素的透明像素，复制相邻前景像素的 BGR 颜色
/// 并保持 `alpha == 0`。这样 GPU 在双线性采样直通 BGRA 纹理时，黑边与白边均不会出现任何
/// 伪白边或伪黑边（原地无分配，仅读取 `alpha > 0` 邻居，完全与遍历顺序无关）。
fn dilate_transparent_edges(width: u32, height: u32, bgra: &mut [u8]) {
    let w = width as usize;
    let h = height as usize;
    if w < 2 || h < 2 || bgra.len() < w * h * 4 {
        return;
    }

    const CARDINAL: [(isize, isize); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];
    const DIAGONAL: [(isize, isize); 4] = [(-1, -1), (1, -1), (-1, 1), (1, 1)];

    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) * 4;
            if bgra[idx + 3] != 0 {
                continue;
            }

            let mut best = [0_u8; 3];
            let mut best_a = 0_u8;

            for (dx, dy) in CARDINAL {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if nx >= 0 && nx < w as isize && ny >= 0 && ny < h as isize {
                    let n_idx = (ny as usize * w + nx as usize) * 4;
                    let na = bgra[n_idx + 3];
                    if na > best_a {
                        best_a = na;
                        best = [bgra[n_idx], bgra[n_idx + 1], bgra[n_idx + 2]];
                    }
                }
            }

            if best_a == 0 {
                for (dx, dy) in DIAGONAL {
                    let nx = x as isize + dx;
                    let ny = y as isize + dy;
                    if nx >= 0 && nx < w as isize && ny >= 0 && ny < h as isize {
                        let n_idx = (ny as usize * w + nx as usize) * 4;
                        let na = bgra[n_idx + 3];
                        if na > best_a {
                            best_a = na;
                            best = [bgra[n_idx], bgra[n_idx + 1], bgra[n_idx + 2]];
                        }
                    }
                }
            }

            if best_a > 0 {
                bgra[idx] = best[0];
                bgra[idx + 1] = best[1];
                bgra[idx + 2] = best[2];
            }
        }
    }
}

/// 将纯预乘前景 `(fg_r, fg_g, fg_b, fg_a)` 直接反预乘并写入直通 BGRA。
#[inline]
fn write_foreground_bgra(fg_r: u8, fg_g: u8, fg_b: u8, fg_a: u8, dst: &mut [u8]) {
    if fg_a == 255 {
        dst[0] = fg_b;
        dst[1] = fg_g;
        dst[2] = fg_r;
        dst[3] = 255;
        return;
    }

    if fg_a == 0 {
        dst[0] = 0;
        dst[1] = 0;
        dst[2] = 0;
        dst[3] = 0;
        return;
    }

    let (r, g, b, a) = unpremultiply(fg_r, fg_g, fg_b, fg_a);
    dst[0] = b;
    dst[1] = g;
    dst[2] = r;
    dst[3] = a;
}

/// 将预乘前景 `(fg_r, fg_g, fg_b, fg_a)` 与预乘背景 `bg` 做 Src-Over 合成并写入直通 BGRA。
#[inline]
fn write_composited_bgra(fg_r: u8, fg_g: u8, fg_b: u8, fg_a: u8, bg: &[u8], dst: &mut [u8]) {
    if fg_a == 255 {
        dst[0] = fg_b;
        dst[1] = fg_g;
        dst[2] = fg_r;
        dst[3] = 255;
        return;
    }

    if fg_a == 0 {
        if bg[3] == 0 {
            dst[0] = 0;
            dst[1] = 0;
            dst[2] = 0;
            dst[3] = 0;
        } else {
            let (r, g, b, a) = unpremultiply(bg[0], bg[1], bg[2], bg[3]);
            dst[0] = b;
            dst[1] = g;
            dst[2] = r;
            dst[3] = a;
        }
        return;
    }

    let (r_p, g_p, b_p, a_p) = if bg[3] == 0 {
        (fg_r, fg_g, fg_b, fg_a)
    } else {
        let inv_a = u16::from(255 - fg_a);
        let r = (u16::from(fg_r) + ((u16::from(bg[0]) * inv_a + 127) / 255)).min(255) as u8;
        let g = (u16::from(fg_g) + ((u16::from(bg[1]) * inv_a + 127) / 255)).min(255) as u8;
        let b = (u16::from(fg_b) + ((u16::from(bg[2]) * inv_a + 127) / 255)).min(255) as u8;
        let a = (u16::from(fg_a) + ((u16::from(bg[3]) * inv_a + 127) / 255)).min(255) as u8;
        (r, g, b, a)
    };

    let (r, g, b, a) = unpremultiply(r_p, g_p, b_p, a_p);
    dst[0] = b;
    dst[1] = g;
    dst[2] = r;
    dst[3] = a;
}

#[inline]
fn unpremultiply(r_p: u8, g_p: u8, b_p: u8, a: u8) -> (u8, u8, u8, u8) {
    if a == 0 {
        (0, 0, 0, 0)
    } else if a == 255 {
        (r_p, g_p, b_p, 255)
    } else {
        let a_u16 = u16::from(a);
        let r = ((u16::from(r_p) * 255 + a_u16 / 2) / a_u16).min(255) as u8;
        let g = ((u16::from(g_p) * 255 + a_u16 / 2) / a_u16).min(255) as u8;
        let b = ((u16::from(b_p) * 255 + a_u16 / 2) / a_u16).min(255) as u8;
        (r, g, b, a)
    }
}
