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

/// 将 WebP 字节原子写入 `<images_dir>/<prefix>/<hash>.webp`，返回 `(rel_path, final_path)`。
pub(super) fn write_webp_atomically(
    images_dir: &Path,
    hash: &str,
    webp_bytes: &[u8],
) -> Result<(String, PathBuf)> {
    let prefix = &hash[..2];
    let rel_path = format!("{prefix}/{hash}.webp");
    let subdir = images_dir.join(prefix);
    fs::create_dir_all(&subdir).map_err(|source| ContentError::Io {
        path: subdir.clone(),
        source,
    })?;

    let final_path = subdir.join(format!("{hash}.webp"));
    let nonce = TEMP_FILE_NONCE.fetch_add(1, Ordering::Relaxed);
    let tmp_path = subdir.join(format!("{hash}.webp.tmp.{}.{nonce}", std::process::id()));

    let write_res = (|| -> std::io::Result<()> {
        let mut file = File::create(&tmp_path)?;
        file.write_all(webp_bytes)?;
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
