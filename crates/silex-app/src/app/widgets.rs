//! 跨页共享应用级组件（实例头像等需结合业务状态解析的展示组件）。

use gpui_kit::{AnyElement, IntoElement, ObjectFit, Styled, StyledImage as _, img, px};
use silex_core::instance::InstanceRecord;

use crate::features::instances::core::helpers::resolve_instance_icon_path;
use crate::ui::widgets::{PixelBlock, PixelBlockKind};

/// 渲染实例头像（优先显示自定义图标，否则回退像素方块）。
pub(crate) fn render_instance_avatar(inst: &InstanceRecord, size: f32, radius: f32) -> AnyElement {
    if let Some(raw_icon) = inst.manifest.icon_path.as_deref()
        && let Some(kind) = PixelBlockKind::from_builtin_path(raw_icon)
    {
        return PixelBlock::new(kind, size)
            .rounded(px(radius))
            .into_any_element();
    }
    if let Some(icon_path) =
        resolve_instance_icon_path(&inst.instance_dir, inst.manifest.icon_path.as_deref())
    {
        return img(icon_path)
            .size(px(size))
            .rounded(px(radius))
            .object_fit(ObjectFit::Cover)
            .into_any_element();
    }
    PixelBlock::new(PixelBlockKind::from_seed(&inst.manifest.id), size)
        .rounded(px(radius))
        .into_any_element()
}
