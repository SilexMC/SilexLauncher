//! 动图流式逐帧解码、内存护栏与紧凑重编码实现。
//!
//! 严禁使用 `collect_frames()` 一次性将整张动图解码进内存；
//! 始终先校验画布尺寸与 `image::Limits`，再逐帧解码、立即缩放到 `<= 128x128` 并释放原始大帧缓冲，
//! 累计达到帧数或字节上限时立即早停，确保峰值解码内存 `< 2 MiB`。

use std::io::Cursor;

use image::codecs::gif::{GifDecoder, GifEncoder, Repeat};
use image::codecs::webp::WebPDecoder;
use image::imageops::FilterType;
use image::{AnimationDecoder as _, Frame, Frames, ImageDecoder as _, Limits};

use crate::cache::image::codec::{
    ANIMATED_ICON_MAX_DIMENSION, ANIMATED_ICON_MAX_FRAMES, MAX_ANIMATED_DECODE_INPUT_BYTES,
    MAX_ANIMATED_DECODED_BYTES, MAX_ANIMATED_ICON_BYTES, MAX_ANIMATED_SINGLE_FRAME_ALLOC_BYTES,
    MAX_ANIMATED_SOURCE_DIMENSION, MAX_REENCODED_ANIMATED_BYTES, encode_rgba_as_webp,
    rgba_needs_light_backdrop, transcode_icon_to_webp_128_with_backdrop,
};
use crate::error::Result;

/// 流式逐帧解码后的规范化帧集合与预算状态。
struct StreamedAnimation {
    frames: Vec<Frame>,
    target_w: u32,
    target_h: u32,
    within_original_budget: bool,
}

/// 构造动图解码器的内存与尺寸护栏。
fn animation_decoder_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_ANIMATED_SOURCE_DIMENSION);
    limits.max_image_height = Some(MAX_ANIMATED_SOURCE_DIMENSION);
    limits.max_alloc = Some(MAX_ANIMATED_SINGLE_FRAME_ALLOC_BYTES);
    limits
}

/// 检查动图原始画布尺寸是否合法且未超出护栏上限。
fn is_allowed_source_dimensions(w: u32, h: u32) -> bool {
    w > 0 && h > 0 && w <= MAX_ANIMATED_SOURCE_DIMENSION && h <= MAX_ANIMATED_SOURCE_DIMENSION
}

/// 检测 GIF 字节是否为多帧动图（带 `Limits` 护栏，仅探查前两帧，避免全量解码）。
fn is_animated_gif(bytes: &[u8]) -> bool {
    if bytes.len() < 14 || (!bytes.starts_with(b"GIF87a") && !bytes.starts_with(b"GIF89a")) {
        return false;
    }
    let Ok(mut decoder) = GifDecoder::new(Cursor::new(bytes)) else {
        return false;
    };
    let (w, h) = decoder.dimensions();
    if !is_allowed_source_dimensions(w, h) {
        return false;
    }
    if decoder.set_limits(animation_decoder_limits()).is_err() {
        return false;
    }
    decoder
        .into_frames()
        .take(2)
        .filter_map(std::result::Result::ok)
        .count()
        >= 2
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

/// 流式逐帧消费帧迭代器：每解出 1 帧立即缩放到 `<= 128x128` 并释放原帧缓冲，
/// 达到帧数或字节预算上限后立即停止迭代。
fn stream_decode_frames(
    frames: Frames<'_>,
    orig_w: u32,
    orig_h: u32,
    raw_len: usize,
) -> Option<StreamedAnimation> {
    let (target_w, target_h) =
        compute_scaled_dimensions(orig_w, orig_h, ANIMATED_ICON_MAX_DIMENSION);
    let per_frame_bytes = (target_w as usize)
        .saturating_mul(target_h as usize)
        .saturating_mul(4)
        .max(1);
    let max_frames_by_mem = (MAX_ANIMATED_DECODED_BYTES / per_frame_bytes).max(1);
    let target_max_frames = ANIMATED_ICON_MAX_FRAMES.min(max_frames_by_mem);

    let orig_fits_budget = orig_w <= ANIMATED_ICON_MAX_DIMENSION
        && orig_h <= ANIMATED_ICON_MAX_DIMENSION
        && raw_len <= MAX_ANIMATED_ICON_BYTES;

    let mut kept_frames = Vec::with_capacity(target_max_frames);
    let mut kept_bytes = 0usize;
    let mut truncated = false;

    for frame_res in frames {
        let Ok(frame) = frame_res else {
            break;
        };
        if kept_frames.len() >= target_max_frames
            || kept_bytes.saturating_add(per_frame_bytes) > MAX_ANIMATED_DECODED_BYTES
        {
            truncated = true;
            break;
        }

        let delay = frame.delay();
        let buf = frame.into_buffer();
        let resized = if buf.dimensions() == (target_w, target_h) {
            buf
        } else {
            image::imageops::resize(&buf, target_w, target_h, FilterType::Triangle)
        };
        kept_frames.push(Frame::from_parts(resized, 0, 0, delay));
        kept_bytes = kept_bytes.saturating_add(per_frame_bytes);

        // 原图本身已超尺寸或体积预算时无需探测后续帧，达到上限立即早停释放解码器
        if !orig_fits_budget
            && (kept_frames.len() >= target_max_frames
                || kept_bytes.saturating_add(per_frame_bytes) > MAX_ANIMATED_DECODED_BYTES)
        {
            truncated = true;
            break;
        }
    }

    if kept_frames.is_empty() {
        return None;
    }

    let within_original_budget = orig_fits_budget
        && !truncated
        && kept_frames.len() >= 2
        && kept_bytes <= MAX_ANIMATED_DECODED_BYTES;

    Some(StreamedAnimation {
        frames: kept_frames,
        target_w,
        target_h,
        within_original_budget,
    })
}

/// 按格式创建带 `Limits` 护栏的动图解码器并执行流式逐帧解码。
fn decode_animation_streaming(raw_bytes: &[u8], ext: &str) -> Option<StreamedAnimation> {
    match ext {
        "gif" => {
            let mut decoder = GifDecoder::new(Cursor::new(raw_bytes)).ok()?;
            let (orig_w, orig_h) = decoder.dimensions();
            if !is_allowed_source_dimensions(orig_w, orig_h) {
                return None;
            }
            decoder.set_limits(animation_decoder_limits()).ok()?;
            stream_decode_frames(decoder.into_frames(), orig_w, orig_h, raw_bytes.len())
        }
        "webp" => {
            let mut decoder = WebPDecoder::new(Cursor::new(raw_bytes)).ok()?;
            let (orig_w, orig_h) = decoder.dimensions();
            if !is_allowed_source_dimensions(orig_w, orig_h) {
                return None;
            }
            decoder.set_limits(animation_decoder_limits()).ok()?;
            stream_decode_frames(decoder.into_frames(), orig_w, orig_h, raw_bytes.len())
        }
        _ => None,
    }
}

/// 将流式解码后的规范化帧集合重编码为紧凑 GIF；若仅剩 1 帧或超出落盘体积上限则降级为静态 WebP。
fn encode_streamed_animation(
    streamed: StreamedAnimation,
    max_reencoded_bytes: usize,
) -> Result<(Vec<u8>, u32, u32, &'static str, bool)> {
    let StreamedAnimation {
        mut frames,
        target_w,
        target_h,
        ..
    } = streamed;

    let first_rgba = frames.first().map(|f| f.buffer().clone()).ok_or_else(|| {
        crate::error::ContentError::Cache {
            detail: "normalized animation produced no frames".to_owned(),
        }
    })?;
    let light_backdrop = rgba_needs_light_backdrop(&first_rgba);

    if frames.len() <= 1 {
        let webp = encode_rgba_as_webp(first_rgba)?;
        return Ok((webp, target_w, target_h, "webp", light_backdrop));
    }

    let mut gif_bytes = Vec::new();
    let encode_ok = (|| -> image::ImageResult<()> {
        let mut encoder = GifEncoder::new_with_speed(&mut gif_bytes, 10);
        encoder.set_repeat(Repeat::Infinite)?;
        encoder.encode_frames(frames.drain(..))?;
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

/// 内部带自定义重编码上限的动图规范化入口（供集成测试验证超 512 KiB 降级分支）。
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
            && let Some(streamed) = decode_animation_streaming(raw_bytes, ext)
        {
            if streamed.within_original_budget
                && let Some(first) = streamed.frames.first()
            {
                let light_backdrop = rgba_needs_light_backdrop(first.buffer());
                return Ok((
                    raw_bytes.to_vec(),
                    streamed.target_w,
                    streamed.target_h,
                    ext,
                    light_backdrop,
                ));
            }
            return encode_streamed_animation(streamed, max_reencoded_bytes);
        }
    }

    let (webp, w, h, light_backdrop) = transcode_icon_to_webp_128_with_backdrop(raw_bytes)?;
    Ok((webp, w, h, "webp", light_backdrop))
}

/// 将图标字节转换为可落盘的缓存格式并同步计算 `light_backdrop`：
/// - 预算内的多帧 GIF / 动图 WebP 原样保留动画；
/// - 超预算动图流式逐帧解码并缩放至 `<= 128x128`，累计保留最多 16 帧且解码总字节 `<= 1 MiB` 后早停重编码为紧凑 GIF；
/// - 超尺寸/超内存护栏、重编码失败或体积 `> 512 KiB` 时降级为静态 128x128 WebP。
///
/// 返回 `(bytes, width, height, extension, light_backdrop)`，其中 `extension` 为 `"gif"` 或 `"webp"`。
pub fn transcode_icon_preserving_animation_with_backdrop(
    raw_bytes: &[u8],
) -> Result<(Vec<u8>, u32, u32, &'static str, bool)> {
    transcode_icon_preserving_animation_inner(raw_bytes, MAX_REENCODED_ANIMATED_BYTES)
}

/// 将图标字节转换为可落盘的缓存格式；多帧 GIF / 动图 WebP 按流式解码与体积预算规范化后保留动画。
///
/// 返回 `(bytes, width, height, extension)`，其中 `extension` 为 `"gif"` 或 `"webp"`。
pub fn transcode_icon_preserving_animation(
    raw_bytes: &[u8],
) -> Result<(Vec<u8>, u32, u32, &'static str)> {
    let (bytes, w, h, ext, _light) = transcode_icon_preserving_animation_with_backdrop(raw_bytes)?;
    Ok((bytes, w, h, ext))
}
