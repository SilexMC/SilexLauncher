//! `silex-skin` 错误类型定义。

use thiserror::Error;

/// 皮肤纹理加载、模型构建与软光栅渲染过程中可能出现的错误。
#[derive(Debug, Error)]
pub enum SkinError {
    /// PNG / 图像字节解码失败。
    #[error("failed to decode skin image: {0}")]
    Decode(#[from] image::ImageError),

    /// 纹理尺寸不合法（非正数或宽高比不符合 Minecraft 皮肤规范）。
    #[error("invalid skin texture dimensions: {width}x{height}")]
    InvalidDimensions {
        /// 纹理宽度（像素）。
        width: u32,
        /// 纹理高度（像素）。
        height: u32,
    },

    /// 原始像素缓冲区长度与宽高不匹配。
    #[error("pixel buffer length mismatch: expected {expected} bytes, got {actual}")]
    BufferLengthMismatch {
        /// 预期字节数（`width * height * 4`）。
        expected: usize,
        /// 实际字节数。
        actual: usize,
    },

    /// 渲染目标视口尺寸无效（宽或高为 0）。
    #[error("invalid render viewport dimensions: {width}x{height}")]
    InvalidViewport {
        /// 目标宽度（像素）。
        width: u32,
        /// 目标高度（像素）。
        height: u32,
    },
}
