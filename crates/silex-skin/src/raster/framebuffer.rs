//! 可复用 CPU 帧缓冲与 4× RGSS MSAA / 1× BGRA 解析输出。

use super::resolve::{resolve_backdrop_into_bgra, resolve_samples_into_bgra};
use crate::error::SkinError;

/// 可复用的 CPU 帧缓冲（支持跨帧复用与纯前景零背景分配）。
///
/// 内部按需保留 1× 背景层（聚光灯与脚底阴影）、角色预乘 RGBA 样本缓冲（1× 或 4× RGSS MSAA）、
/// Z-Buffer 以及可选的直通 BGRA 输出缓冲（调用直出渲染接口时可跳过内部 BGRA 副本分配）。
#[derive(Debug, Default)]
pub struct FrameBuffer {
    pub(super) out_w: u32,
    pub(super) out_h: u32,
    pub(super) msaa_4x: bool,
    pub(super) has_backdrop: bool,
    /// 1× 物理分辨率背景层（聚光灯 + 脚底阴影，预乘 Alpha RGBA，仅在启用背景时分配）。
    pub(super) bg_premul: Vec<u8>,
    /// 角色预乘 Alpha RGBA 缓冲（1× 为 `out_w * out_h * 4`，4× MSAA 为 `out_w * out_h * 16`）。
    pub(super) color_premul: Vec<u8>,
    /// 深度缓冲（1× 为 `out_w * out_h`，4× MSAA 为 `out_w * out_h * 4`）。
    pub(super) depth: Vec<f32>,
    /// 可选内部直通 BGRA 输出缓冲（尺寸 `out_w * out_h * 4`，直出路径下保持零分配）。
    pub(super) output_bgra: Vec<u8>,
}

impl FrameBuffer {
    /// 创建空帧缓冲（首次渲染时按需分配并跨帧复用）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 确保内部缓冲与目标物理尺寸、抗锯齿开关、背景需求及内部输出开关匹配，并清空颜色与深度缓冲。
    pub(super) fn prepare(
        &mut self,
        out_w: u32,
        out_h: u32,
        msaa_4x: bool,
        need_backdrop: bool,
        allocate_output: bool,
    ) -> Result<(), SkinError> {
        if out_w == 0 || out_h == 0 {
            return Err(SkinError::InvalidViewport {
                width: out_w,
                height: out_h,
            });
        }
        let samples = if msaa_4x { 4_usize } else { 1_usize };
        let out_pixels = (out_w as usize).saturating_mul(out_h as usize);
        let sample_count = out_pixels.saturating_mul(samples);

        self.out_w = out_w;
        self.out_h = out_h;
        self.msaa_4x = msaa_4x;
        self.has_backdrop = need_backdrop;

        if need_backdrop {
            self.bg_premul.resize(out_pixels * 4, 0);
            self.bg_premul.fill(0);
        } else if self.bg_premul.capacity() > 0 {
            self.bg_premul.clear();
            self.bg_premul.shrink_to_fit();
        }

        self.color_premul.resize(sample_count * 4, 0);
        self.color_premul.fill(0);

        self.depth.resize(sample_count, f32::INFINITY);
        self.depth.fill(f32::INFINITY);

        if allocate_output {
            self.output_bgra.resize(out_pixels * 4, 0);
        } else if self.output_bgra.capacity() > 0 {
            self.output_bgra.clear();
            self.output_bgra.shrink_to_fit();
        }

        Ok(())
    }

    /// 释放内部堆缓冲内存（切页离开衣柜时可主动调用以压低常驻内存）。
    pub fn shrink_and_clear(&mut self) {
        self.out_w = 0;
        self.out_h = 0;
        self.msaa_4x = false;
        self.has_backdrop = false;
        self.bg_premul.clear();
        self.bg_premul.shrink_to_fit();
        self.color_premul.clear();
        self.color_premul.shrink_to_fit();
        self.depth.clear();
        self.depth.shrink_to_fit();
        self.output_bgra.clear();
        self.output_bgra.shrink_to_fit();
    }

    /// 当前输出宽度（像素）。
    #[must_use]
    pub fn width(&self) -> u32 {
        self.out_w
    }

    /// 当前输出高度（像素）。
    #[must_use]
    pub fn height(&self) -> u32 {
        self.out_h
    }

    /// 获取内部直通 BGRA 输出字节切片（适用于常规 `render` / `render_with_cape` 接口）。
    #[must_use]
    pub fn bgra_bytes(&self) -> &[u8] {
        &self.output_bgra
    }

    /// 移出内部直通 BGRA 输出缓冲所有权，避免额外整帧拷贝。
    #[must_use]
    pub fn take_output_bgra(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.output_bgra)
    }

    /// 将当前样本缓冲直接解析为直通 BGRA 字节并写入调用方提供的 `out` 缓冲。
    ///
    /// 当当前帧未启用背景层（纯前景渲染）时自动走纯前景快速路径，不读取背景缓冲；
    /// `dilate_edges` 为 `true` 时会原地执行透明边缘颜色扩张。
    pub fn resolve_into_bgra(&self, dilate_edges: bool, out: &mut Vec<u8>) {
        let byte_len = (self.out_w as usize)
            .saturating_mul(self.out_h as usize)
            .saturating_mul(4);
        out.resize(byte_len, 0);
        if byte_len == 0 {
            return;
        }
        let bg = self
            .has_backdrop
            .then_some(self.bg_premul.as_slice())
            .filter(|buf| buf.len() >= byte_len);
        resolve_samples_into_bgra(
            self.out_w,
            self.out_h,
            self.msaa_4x,
            &self.color_premul,
            bg,
            dilate_edges,
            out,
        );
    }

    /// 拷贝转换为直通 RGBA 字节缓冲（适用于 PNG/WebP 编码与像素测试）。
    #[must_use]
    pub fn to_rgba_bytes(&self) -> Vec<u8> {
        let mut rgba = Vec::with_capacity(self.output_bgra.len());
        for px in self.output_bgra.as_chunks::<4>().0 {
            rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
        rgba
    }

    /// 当前背景层缓冲已分配容量（字节）；纯前景模式下应为 `0`。
    #[must_use]
    pub fn backdrop_buffer_capacity(&self) -> usize {
        self.bg_premul.capacity()
    }

    /// 当前内部直通 BGRA 输出缓冲已分配容量（字节）；直出渲染路径下应为 `0`。
    #[must_use]
    pub fn output_buffer_capacity(&self) -> usize {
        self.output_bgra.capacity()
    }

    /// 将角色样本缓冲与可选 1× 背景层解析写入 `self.output_bgra`。
    pub(super) fn resolve_to_bgra(&mut self, dilate_edges: bool) {
        let byte_len = (self.out_w as usize)
            .saturating_mul(self.out_h as usize)
            .saturating_mul(4);
        self.output_bgra.resize(byte_len, 0);
        if byte_len == 0 {
            return;
        }
        let bg = self
            .has_backdrop
            .then_some(self.bg_premul.as_slice())
            .filter(|buf| buf.len() >= byte_len);
        resolve_samples_into_bgra(
            self.out_w,
            self.out_h,
            self.msaa_4x,
            &self.color_premul,
            bg,
            dilate_edges,
            &mut self.output_bgra,
        );
    }

    /// 仅将 1× 背景层（聚光灯与脚底阴影）解析为直通 BGRA 写入 `self.output_bgra`。
    pub(super) fn resolve_backdrop_only_to_bgra(&mut self) {
        let byte_len = (self.out_w as usize)
            .saturating_mul(self.out_h as usize)
            .saturating_mul(4);
        self.output_bgra.resize(byte_len, 0);
        resolve_backdrop_into_bgra(&self.bg_premul, &mut self.output_bgra);
    }

    /// 仅将 1× 背景层（聚光灯与脚底阴影）直接解析写入调用方提供的直通 BGRA 缓冲。
    pub(super) fn resolve_backdrop_only_into_bgra(&self, out: &mut Vec<u8>) {
        let byte_len = (self.out_w as usize)
            .saturating_mul(self.out_h as usize)
            .saturating_mul(4);
        out.resize(byte_len, 0);
        resolve_backdrop_into_bgra(&self.bg_premul, out);
    }
}
