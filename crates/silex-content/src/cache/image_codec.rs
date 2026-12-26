//! 远程图标编解码、哈希摘要、透明底色检测与原子落盘辅助函数。

use std::fs::{self, File};
use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use image::{GenericImageView as _, ImageFormat};
use sha2::{Digest as _, Sha256};

use crate::error::{ContentError, Result};

/// 图标转码后的最大边长（像素）。
pub const ICON_MAX_DIMENSION: u32 = 128;

/// 动图图标原始字节保留上限（超过则降级为静态 128x128 WebP）。
pub const MAX_ANIMATED_ICON_BYTES: usize = 5 * 1024 * 1024;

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

/// 将任意受支持格式（PNG / JPEG / WebP / GIF 首帧）的图片字节解码、等比缩放至 `<= 128x128` 并编码为 WebP。
///
/// 返回 `(webp_bytes, width, height)`。
pub fn transcode_icon_to_webp_128(raw_bytes: &[u8]) -> Result<(Vec<u8>, u32, u32)> {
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

    let (out_w, out_h) = resized.dimensions();
    let mut out_bytes = Vec::new();
    resized
        .write_to(&mut Cursor::new(&mut out_bytes), ImageFormat::WebP)
        .map_err(|err| ContentError::Cache {
            detail: format!("failed to encode webp icon: {err}"),
        })?;

    Ok((out_bytes, out_w, out_h))
}

/// 检测图标字节是否具有明显透明背景（用于决定是否在 UI 图标容器内垫纯白底色）。
///
/// 仅采样四条边中间 50% 区域（避开圆角矩形或圆形图标的四角透明区），
/// 避免给本身不透明的方形/圆角方形图标误加白底与白边。
pub fn icon_needs_light_backdrop(bytes: &[u8]) -> bool {
    let Ok(img) = image::load_from_memory(bytes) else {
        return false;
    };
    if !img.color().has_alpha() {
        return false;
    }

    let rgba = img.to_rgba8();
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

/// 检测 GIF 字节是否为多帧动图（仅解析头部/前两帧，避免全量解码）。
fn is_animated_gif(bytes: &[u8]) -> bool {
    if bytes.len() < 14 || (!bytes.starts_with(b"GIF87a") && !bytes.starts_with(b"GIF89a")) {
        return false;
    }
    use image::AnimationDecoder as _;
    let Ok(decoder) = image::codecs::gif::GifDecoder::new(Cursor::new(bytes)) else {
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

/// 将图标字节转换为可落盘的缓存格式；多帧 GIF / 动图 WebP 在体积上限内原样保留动画。
///
/// 返回 `(bytes, width, height, extension)`，其中 `extension` 为 `"gif"` 或 `"webp"`。
pub fn transcode_icon_preserving_animation(
    raw_bytes: &[u8],
) -> Result<(Vec<u8>, u32, u32, &'static str)> {
    if raw_bytes.len() <= MAX_ANIMATED_ICON_BYTES {
        let anim_ext = if is_animated_gif(raw_bytes) {
            Some("gif")
        } else if is_animated_webp(raw_bytes) {
            Some("webp")
        } else {
            None
        };
        if let Some(ext) = anim_ext
            && let Ok(img) = image::load_from_memory(raw_bytes)
        {
            let (w, h) = img.dimensions();
            return Ok((raw_bytes.to_vec(), w, h, ext));
        }
    }
    let (webp, w, h) = transcode_icon_to_webp_128(raw_bytes)?;
    Ok((webp, w, h, "webp"))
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
