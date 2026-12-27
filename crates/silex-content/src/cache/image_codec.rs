//! 远程图标编解码、动图预算规范化、哈希摘要、透明底色检测与原子落盘辅助函数。

use std::fs::{self, File};
use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use image::codecs::gif::{GifDecoder, GifEncoder, Repeat};
use image::codecs::webp::WebPDecoder;
use image::imageops::FilterType;
use image::{
    AnimationDecoder as _, Delay, DynamicImage, Frame, GenericImageView as _, ImageFormat,
    RgbaImage,
};
use sha2::{Digest as _, Sha256};

use crate::error::{ContentError, Result};

/// 图标转码后的最大边长（像素）。
pub const ICON_MAX_DIMENSION: u32 = 128;

/// 动图图标原始字节保留上限（超过则进入缩放/抽帧或静态降级）。
pub const MAX_ANIMATED_ICON_BYTES: usize = 5 * 1024 * 1024;

/// 动图图标规范化后的最大边长（像素）。
pub const ANIMATED_ICON_MAX_DIMENSION: u32 = 128;

/// 动图图标规范化后的最大帧数上限。
pub const ANIMATED_ICON_MAX_FRAMES: usize = 24;

/// 单张动图解码为 RGBA 帧后的内存体积上限（2 MiB）。
pub const MAX_ANIMATED_DECODED_BYTES: usize = 2 * 1024 * 1024;

/// 重编码后的紧凑动图落盘字节上限（512 KiB；超出则降级为静态 128x128 WebP）。
pub const MAX_REENCODED_ANIMATED_BYTES: usize = 512 * 1024;

/// 拒绝尝试全帧解码的极端超大原始动图上限（32 MiB），超过直接降级静态首帧。
const MAX_ANIMATED_DECODE_INPUT_BYTES: usize = 32 * 1024 * 1024;

/// 原子写临时文件自增序号，避免同进程并发写冲突。
static TEMP_FILE_NONCE: AtomicU64 = AtomicU64::new(1);

/// 计算源 URL 的 SHA-256 十六进制小写摘要（用作 `image_cache.url_hash` 及磁盘文件名）。
pub fn url_hash(source_url: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(source_url.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// 将任意受支持格式（PNG / JPEG / WebP / GIF 首帧）的图片字节解码、等比缩放至 `<= 128x128` 并编码为 WebP，
/// 同时在单次解码中计算透明底色判定结果。
///
/// 返回 `(webp_bytes, width, height, light_backdrop)`。
pub fn transcode_icon_to_webp_128_with_backdrop(
    raw_bytes: &[u8],
) -> Result<(Vec<u8>, u32, u32, bool)> {
    if raw_bytes.is_empty() {
        return Err(ContentError::Cache {
            detail: "empty image payload".to_owned(),
        });
    }

    let img = image::load_from_memory(raw_bytes).map_err(|err| ContentError::Cache {
        detail: format!("failed to decode image: {err}"),
    })?;

    let (w, h) = img.dimensions();
    let resized = if w > ICON_MAX_DIMENSION || h > ICON_MAX_DIMENSION {
        img.thumbnail(ICON_MAX_DIMENSION, ICON_MAX_DIMENSION)
    } else {
        img
    };

    let light_backdrop = image_needs_light_backdrop(&resized);
    let (out_w, out_h) = resized.dimensions();
    let mut out_bytes = Vec::new();
    resized
        .write_to(&mut Cursor::new(&mut out_bytes), ImageFormat::WebP)
        .map_err(|err| ContentError::Cache {
            detail: format!("failed to encode webp icon: {err}"),
        })?;

    Ok((out_bytes, out_w, out_h, light_backdrop))
}

/// 将任意受支持格式（PNG / JPEG / WebP / GIF 首帧）的图片字节解码、等比缩放至 `<= 128x128` 并编码为 WebP。
///
/// 返回 `(webp_bytes, width, height)`。
pub fn transcode_icon_to_webp_128(raw_bytes: &[u8]) -> Result<(Vec<u8>, u32, u32)> {
    let (bytes, w, h, _light) = transcode_icon_to_webp_128_with_backdrop(raw_bytes)?;
    Ok((bytes, w, h))
}

/// 基于已解码的 [`RgbaImage`] 判定图标是否具有明显透明背景。
fn rgba_needs_light_backdrop(rgba: &RgbaImage) -> bool {
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return false;
    }

    let mut transparent = 0usize;
    let mut total = 0usize;

    let x_start = w / 4;
    let x_end = (w * 3) / 4;
    let y_start = h / 4;
    let y_end = (h * 3) / 4;
    let depth = (w.min(h) / 16).clamp(1, 3);

    for x in x_start..x_end {
        for d in 0..depth {
            if rgba.get_pixel(x, d)[3] < 200 {
                transparent += 1;
            }
            if rgba.get_pixel(x, h - 1 - d)[3] < 200 {
                transparent += 1;
            }
            total += 2;
        }
    }

    for y in y_start..y_end {
        for d in 0..depth {
            if rgba.get_pixel(d, y)[3] < 200 {
                transparent += 1;
            }
            if rgba.get_pixel(w - 1 - d, y)[3] < 200 {
                transparent += 1;
            }
            total += 2;
        }
    }

    total > 0 && (transparent as f32 / total as f32) > 0.15
}

/// 基于已解码的 [`DynamicImage`] 判定图标是否具有明显透明背景。
pub(crate) fn image_needs_light_backdrop(img: &DynamicImage) -> bool {
    if !img.color().has_alpha() {
        return false;
    }
    let rgba = img.to_rgba8();
    rgba_needs_light_backdrop(&rgba)
}

/// 检测图标字节是否具有明显透明背景（用于决定是否在 UI 图标容器内垫纯白底色）。
///
/// 仅采样四条边中间 50% 区域（避开圆角矩形或圆形图标的四角透明区），
/// 避免给本身不透明的方形/圆角方形图标误加白底与白边。
pub fn icon_needs_light_backdrop(bytes: &[u8]) -> bool {
    let Ok(img) = image::load_from_memory(bytes) else {
        return false;
    };
    image_needs_light_backdrop(&img)
}

/// 检测 GIF 字节是否为多帧动图（仅解析头部/前两帧，避免全量解码）。
fn is_animated_gif(bytes: &[u8]) -> bool {
    if bytes.len() < 14 || (!bytes.starts_with(b"GIF87a") && !bytes.starts_with(b"GIF89a")) {
        return false;
    }
    let Ok(decoder) = GifDecoder::new(Cursor::new(bytes)) else {
        return false;
    };
    decoder.into_frames().take(2).count() >= 2
}

/// 检测 WebP 字节是否为动图（通过 RIFF/WEBP 容器中的 `VP8X` 动画标志位 `0x02` 判断）。
fn is_animated_webp(bytes: &[u8]) -> bool {
    if bytes.len() < 21 || !bytes.starts_with(b"RIFF") || &bytes[8..12] != b"WEBP" {
        return false;
    }
    let mut offset = 12usize;
    while offset + 8 <= bytes.len() {
        let chunk_id = &bytes[offset..offset + 4];
        let chunk_size = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        if chunk_id == b"VP8X" && offset + 9 <= bytes.len() {
            return (bytes[offset + 8] & 0x02) != 0;
        }
        let padded = chunk_size.saturating_add(chunk_size & 1);
        let Some(next) = offset.checked_add(8).and_then(|v| v.checked_add(padded)) else {
            return false;
        };
        offset = next;
    }
    false
}

/// 等比计算缩放后的目标宽高（保持纵横比且最大边不超过 `max_dim`）。
fn compute_scaled_dimensions(w: u32, h: u32, max_dim: u32) -> (u32, u32) {
    let w = w.max(1);
    let h = h.max(1);
    if w <= max_dim && h <= max_dim {
        return (w, h);
    }
    if w >= h {
        let scaled_h = ((u64::from(h) * u64::from(max_dim) + u64::from(w) / 2) / u64::from(w))
            .clamp(1, u64::from(max_dim)) as u32;
        (max_dim, scaled_h)
    } else {
        let scaled_w = ((u64::from(w) * u64::from(max_dim) + u64::from(h) / 2) / u64::from(h))
            .clamp(1, u64::from(max_dim)) as u32;
        (scaled_w, max_dim)
    }
}

/// 解码多帧动图（支持 GIF / 动图 WebP）。
fn decode_animation_frames(raw_bytes: &[u8], ext: &str) -> Option<Vec<Frame>> {
    match ext {
        "gif" => GifDecoder::new(Cursor::new(raw_bytes))
            .ok()?
            .into_frames()
            .collect_frames()
            .ok(),
        "webp" => WebPDecoder::new(Cursor::new(raw_bytes))
            .ok()?
            .into_frames()
            .collect_frames()
            .ok(),
        _ => None,
    }
}

/// 将单张已缩放的 [`RgbaImage`] 编码为静态 WebP。
fn encode_rgba_as_webp(rgba: RgbaImage) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    DynamicImage::ImageRgba8(rgba)
        .write_to(&mut Cursor::new(&mut out), ImageFormat::WebP)
        .map_err(|err| ContentError::Cache {
            detail: format!("failed to encode fallback static webp icon: {err}"),
        })?;
    Ok(out)
}

/// 对超预算的动图帧序列执行均匀抽帧（累加跳过帧的 `Delay`）、等比缩放与紧凑 GIF 重编码；
/// 若重编码失败或体积超过 `max_reencoded_bytes`，自动降级为首帧静态 WebP。
fn normalize_animated_frames(
    frames: Vec<Frame>,
    max_reencoded_bytes: usize,
) -> Result<(Vec<u8>, u32, u32, &'static str, bool)> {
    let Some(first) = frames.first() else {
        return Err(ContentError::Cache {
            detail: "animated image has no frames".to_owned(),
        });
    };
    let (orig_w, orig_h) = first.buffer().dimensions();
    let (target_w, target_h) =
        compute_scaled_dimensions(orig_w, orig_h, ANIMATED_ICON_MAX_DIMENSION);

    let per_frame_bytes = (target_w as usize)
        .saturating_mul(target_h as usize)
        .saturating_mul(4)
        .max(1);
    let max_frames_by_mem = (MAX_ANIMATED_DECODED_BYTES / per_frame_bytes).max(1);
    let target_max_frames = ANIMATED_ICON_MAX_FRAMES.min(max_frames_by_mem);

    let total_frames = frames.len();
    let keep_count = total_frames.min(target_max_frames);

    let mut normalized_frames = Vec::with_capacity(keep_count);
    let mut first_resized_rgba: Option<RgbaImage> = None;

    if total_frames <= keep_count {
        for frame in frames {
            let delay = frame.delay();
            let buf = frame.into_buffer();
            let resized = if buf.dimensions() == (target_w, target_h) {
                buf
            } else {
                image::imageops::resize(&buf, target_w, target_h, FilterType::Triangle)
            };
            if first_resized_rgba.is_none() {
                first_resized_rgba = Some(resized.clone());
            }
            normalized_frames.push(Frame::from_parts(resized, 0, 0, delay));
        }
    } else {
        let mut iter = frames.into_iter().enumerate().peekable();
        for bucket in 0..keep_count {
            let start = (bucket * total_frames) / keep_count;
            let end = ((bucket + 1) * total_frames) / keep_count;
            let mut representative: Option<Frame> = None;
            let mut merged_duration = Duration::ZERO;
            let mut fallback_delay: Option<Delay> = None;

            while let Some((idx, _)) = iter.peek() {
                if *idx >= end {
                    break;
                }
                if let Some((cur_idx, frame)) = iter.next() {
                    let d = frame.delay();
                    merged_duration = merged_duration.saturating_add(Duration::from(d));
                    if cur_idx == start {
                        fallback_delay = Some(d);
                        representative = Some(frame);
                    }
                }
            }

            if let Some(rep) = representative {
                let final_delay = if !merged_duration.is_zero() {
                    Delay::from_saturating_duration(merged_duration)
                } else {
                    fallback_delay.unwrap_or_else(|| rep.delay())
                };
                let buf = rep.into_buffer();
                let resized = if buf.dimensions() == (target_w, target_h) {
                    buf
                } else {
                    image::imageops::resize(&buf, target_w, target_h, FilterType::Triangle)
                };
                if first_resized_rgba.is_none() {
                    first_resized_rgba = Some(resized.clone());
                }
                normalized_frames.push(Frame::from_parts(resized, 0, 0, final_delay));
            }
        }
    }

    let first_rgba = first_resized_rgba.ok_or_else(|| ContentError::Cache {
        detail: "normalized animation produced no frames".to_owned(),
    })?;
    let light_backdrop = rgba_needs_light_backdrop(&first_rgba);

    // 若抽帧后仅剩 1 帧，直接编码为静态 WebP 即可
    if normalized_frames.len() <= 1 {
        let webp = encode_rgba_as_webp(first_rgba)?;
        return Ok((webp, target_w, target_h, "webp", light_backdrop));
    }

    let mut gif_bytes = Vec::new();
    let encode_ok = (|| -> image::ImageResult<()> {
        let mut encoder = GifEncoder::new_with_speed(&mut gif_bytes, 10);
        encoder.set_repeat(Repeat::Infinite)?;
        encoder.encode_frames(normalized_frames)?;
        Ok(())
    })()
    .is_ok();

    if encode_ok && !gif_bytes.is_empty() && gif_bytes.len() <= max_reencoded_bytes {
        Ok((gif_bytes, target_w, target_h, "gif", light_backdrop))
    } else {
        let webp = encode_rgba_as_webp(first_rgba)?;
        Ok((webp, target_w, target_h, "webp", light_backdrop))
    }
}

/// 内部带自定义重编码上限的动图规范化入口（供单元测试验证超 512 KiB 降级分支）。
#[cfg(test)]
pub(crate) fn transcode_icon_preserving_animation_with_budget(
    raw_bytes: &[u8],
    max_reencoded_bytes: usize,
) -> Result<(Vec<u8>, u32, u32, &'static str, bool)> {
    transcode_icon_preserving_animation_inner(raw_bytes, max_reencoded_bytes)
}

fn transcode_icon_preserving_animation_inner(
    raw_bytes: &[u8],
    max_reencoded_bytes: usize,
) -> Result<(Vec<u8>, u32, u32, &'static str, bool)> {
    if raw_bytes.len() <= MAX_ANIMATED_DECODE_INPUT_BYTES {
        let anim_ext = if is_animated_gif(raw_bytes) {
            Some("gif")
        } else if is_animated_webp(raw_bytes) {
            Some("webp")
        } else {
            None
        };

        if let Some(ext) = anim_ext
            && let Some(frames) = decode_animation_frames(raw_bytes, ext)
            && frames.len() >= 2
            && let Some(first) = frames.first()
        {
            let (w, h) = first.buffer().dimensions();
            let decoded_bytes = (w as usize)
                .saturating_mul(h as usize)
                .saturating_mul(4)
                .saturating_mul(frames.len());
            let within_budget = raw_bytes.len() <= MAX_ANIMATED_ICON_BYTES
                && w <= ANIMATED_ICON_MAX_DIMENSION
                && h <= ANIMATED_ICON_MAX_DIMENSION
                && frames.len() <= ANIMATED_ICON_MAX_FRAMES
                && decoded_bytes <= MAX_ANIMATED_DECODED_BYTES;

            if within_budget {
                let light_backdrop = rgba_needs_light_backdrop(first.buffer());
                return Ok((raw_bytes.to_vec(), w, h, ext, light_backdrop));
            }
            return normalize_animated_frames(frames, max_reencoded_bytes);
        }
    }

    let (webp, w, h, light_backdrop) = transcode_icon_to_webp_128_with_backdrop(raw_bytes)?;
    Ok((webp, w, h, "webp", light_backdrop))
}

/// 将图标字节转换为可落盘的缓存格式并同步计算 `light_backdrop`：
/// - 预算内的多帧 GIF / 动图 WebP 原样保留动画；
/// - 超预算动图自动等比缩放至 `<= 128x128`、均匀抽帧至 `<= 24` 帧（累加跳过帧时长）并重编码为紧凑 GIF；
/// - 重编码失败或体积 `> 512 KiB` 时降级为静态 128x128 WebP。
///
/// 返回 `(bytes, width, height, extension, light_backdrop)`，其中 `extension` 为 `"gif"` 或 `"webp"`。
pub fn transcode_icon_preserving_animation_with_backdrop(
    raw_bytes: &[u8],
) -> Result<(Vec<u8>, u32, u32, &'static str, bool)> {
    transcode_icon_preserving_animation_inner(raw_bytes, MAX_REENCODED_ANIMATED_BYTES)
}

/// 将图标字节转换为可落盘的缓存格式；多帧 GIF / 动图 WebP 按解码与体积预算规范化后保留动画。
///
/// 返回 `(bytes, width, height, extension)`，其中 `extension` 为 `"gif"` 或 `"webp"`。
pub fn transcode_icon_preserving_animation(
    raw_bytes: &[u8],
) -> Result<(Vec<u8>, u32, u32, &'static str)> {
    let (bytes, w, h, ext, _light) = transcode_icon_preserving_animation_with_backdrop(raw_bytes)?;
    Ok((bytes, w, h, ext))
}

/// 将图标字节原子写入 `<images_dir>/<prefix>/<hash>.<ext>`，返回 `(rel_path, final_path)`。
pub(super) fn write_icon_atomically(
    images_dir: &Path,
    hash: &str,
    ext: &str,
    bytes: &[u8],
) -> Result<(String, PathBuf)> {
    let prefix = &hash[..2];
    let rel_path = format!("{prefix}/{hash}.{ext}");
    let subdir = images_dir.join(prefix);
    fs::create_dir_all(&subdir).map_err(|source| ContentError::Io {
        path: subdir.clone(),
        source,
    })?;

    let final_path = subdir.join(format!("{hash}.{ext}"));
    let nonce = TEMP_FILE_NONCE.fetch_add(1, Ordering::Relaxed);
    let tmp_path = subdir.join(format!("{hash}.{ext}.tmp.{}.{nonce}", std::process::id()));

    let write_res = (|| -> std::io::Result<()> {
        let mut file = File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.flush()?;
        Ok(())
    })();

    if let Err(source) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(ContentError::Io {
            path: tmp_path,
            source,
        });
    }

    if let Err(source) = fs::rename(&tmp_path, &final_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(ContentError::Io {
            path: final_path,
            source,
        });
    }

    Ok((rel_path, final_path))
}

/// 将 WebP 字节原子写入 `<images_dir>/<prefix>/<hash>.webp`，返回 `(rel_path, final_path)`。
#[allow(dead_code)]
pub(super) fn write_webp_atomically(
    images_dir: &Path,
    hash: &str,
    webp_bytes: &[u8],
) -> Result<(String, PathBuf)> {
    write_icon_atomically(images_dir, hash, "webp", webp_bytes)
}
