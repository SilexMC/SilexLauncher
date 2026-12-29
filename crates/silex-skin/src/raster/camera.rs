//! 单帧渲染参数配置与透视相机矩阵计算。

use glam::{Mat4, Vec3};

use super::backdrop::SpotlightConfig;

/// 单帧渲染参数配置。
#[derive(Debug, Clone, Copy)]
pub struct RenderConfig {
    /// 目标输出宽度（逻辑像素）。
    pub width: u32,
    /// 目标输出高度（逻辑像素）。
    pub height: u32,
    /// 是否启用 4× RGSS MSAA 边缘抗锯齿（4 旋转网格覆盖率采样 + 1× 质心像素着色）。
    pub ssaa: bool,
    /// 角色绕 Y 轴水平旋转角（弧度，`0.0` 为正对镜头）。
    pub yaw_rad: f32,
    /// 相机俯仰角（弧度，正值代表略微俯视，默认约 `0.18` ≈ 10°）。
    pub pitch_rad: f32,
    /// 相机距角色中心的基准距离（默认 `4.35`，数值越小角色在画面中占比越大）。
    pub camera_distance: f32,
    /// 相机注视目标的 Y 轴偏移（默认 `-0.02`，开启底部聚光灯舞台时可设为 `-0.08` 留出脚底光斑空间）。
    pub camera_target_y: f32,
    /// 是否绘制脚底柔和接触阴影。
    pub ground_shadow: bool,
    /// 可选舞台聚光灯效果（为 `Some` 时在角色背后与脚底绘制柔和光晕与光斑）。
    pub spotlight: Option<SpotlightConfig>,
}

impl RenderConfig {
    /// 构造默认视口渲染参数（开启 4× RGSS MSAA、轻微侧视角与脚底柔影）。
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            ssaa: true,
            yaw_rad: -0.35,
            pitch_rad: 0.16,
            camera_distance: 4.35,
            camera_target_y: -0.02,
            ground_shadow: true,
            spotlight: None,
        }
    }
}

/// 计算统一的透视相机 `view` 与 `view_proj` 矩阵（角色与独立背景层严格对齐）。
pub(super) fn compute_camera_matrices(rw: f32, rh: f32, config: &RenderConfig) -> (Mat4, Mat4) {
    let aspect = rw / rh.max(1.0);
    let fov_y = 36.0_f32.to_radians();
    let proj = Mat4::perspective_rh(fov_y, aspect, 0.1, 20.0);

    let base_dist = config.camera_distance.clamp(2.8, 7.0);
    let dist = if aspect < 0.62 {
        base_dist * (0.62 / aspect)
    } else {
        base_dist
    };
    let pitch = config.pitch_rad.clamp(-0.6, 0.6);
    let eye = Vec3::new(0.0, dist * pitch.sin() + 0.05, dist * pitch.cos());
    let target = Vec3::new(0.0, config.camera_target_y, 0.0);
    let view = Mat4::look_at_rh(eye, target, Vec3::Y);
    (view, proj * view)
}
