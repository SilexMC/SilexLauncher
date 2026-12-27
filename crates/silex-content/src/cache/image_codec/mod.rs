//! 远程图标编解码、动图预算规范化、哈希摘要、透明底色检测与原子落盘辅助函数。

mod animated;

use std::fs::{self, File};
use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use image::{DynamicImage, GenericImageView as _, ImageFormat, RgbaImage};
use sha2::{Digest as _, Sha256};

#[cfg(test)]
pub(crate) use animated::transcode_icon_preserving_animation_with_budget;
pub use animated::{
    transcode_icon_preserving_animation, transcode_icon_preserving_animation_with_backdrop,
};

use crate::error::{ContentError, Result};

/// 图标转码后的最大边长（像素）。
pub const ICON_MAX_DIMENSION: u32 = 128;

/// 动图图标原始字节保留上限（超过则进入缩放/截断或静态降级）。
pub const MAX_ANIMATED_ICON_BYTES: usize = 5 * 1024 * 1024;

/// 动图图标规范化后的最大边长（像素）。
pub const ANIMATED_ICON_MAX_DIMENSION: u32 = 128;

/// 动图图标规范化后的最大帧数上限（收紧至 16 帧）。
pub const ANIMATED_ICON_MAX_FRAMES: usize = 16;

/// 单张动图解码为 RGBA 帧后的内存体积上限（1 MiB）。
pub const MAX_ANIMATED_DECODED_BYTES: usize = 1024 * 1024;

/// 重编码后的紧凑动图落盘字节上限（512 KiB；超出则降级为静态 128x128 WebP）。
pub const MAX_REENCODED_ANIMATED_BYTES: usize = 512 * 1024;

/// 拒绝尝试动图逐帧解码的极端超大原始输入上限（8 MiB），超过直接降级静态首帧。
pub(super) const MAX_ANIMATED_DECODE_INPUT_BYTES: usize = 8 * 1024 * 1024;

/// 动图原始画布允许的最大单边像素数，超过直接早停降级为静态首帧。
pub(super) const MAX_ANIMATED_SOURCE_DIMENSION: u32 = 2048;

/// 动图解码器单帧/画布最大内存分配上限（16 MiB），防止高分辨率解码炸弹。
pub(super) const MAX_ANIMATED_SINGLE_FRAME_ALLOC_BYTES: u64 = 16 * 1024 * 1024;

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
pub(super) fn rgba_needs_light_backdrop(rgba: &RgbaImage) -> bool {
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

/// 将单张已缩放的 [`RgbaImage`] 编码为静态 WebP。
pub(super) fn encode_rgba_as_webp(rgba: RgbaImage) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    DynamicImage::ImageRgba8(rgba)
        .write_to(&mut Cursor::new(&mut out), ImageFormat::WebP)
        .map_err(|err| ContentError::Cache {
            detail: format!("failed to encode fallback static webp icon: {err}"),
        })?;
    Ok(out)
}

/// 将图标字节原子写入 `<images_dir>/<prefix>/<hash>.<ext>`，返回 `(rel_path, final_path)`。
pub(in crate::cache) fn write_icon_atomically(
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
pub(in crate::cache) fn write_webp_atomically(
    images_dir: &Path,
    hash: &str,
    webp_bytes: &[u8],
) -> Result<(String, PathBuf)> {
    write_icon_atomically(images_dir, hash, "webp", webp_bytes)
}
