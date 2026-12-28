//! 跨页共享应用级组件（实例头像与纯路径解析辅助）。

use std::path::{Path, PathBuf};

use gpui_kit::{AnyElement, IntoElement, ObjectFit, Styled, StyledImage as _, img, px};
use silex_core::instance::InstanceRecord;

use crate::ui::widgets::{PixelBlock, PixelBlockKind};

/// 解析实例清单中的图标路径（相对路径相对于实例目录，不执行磁盘 stat）。
pub(crate) fn resolve_instance_icon_path(
    instance_dir: &Path,
    icon_path: Option<&Path>,
) -> Option<PathBuf> {
    let raw = icon_path?;
    if raw.as_os_str().is_empty() {
        return None;
    }
    if raw.is_absolute() {
        Some(raw.to_path_buf())
    } else {
        Some(instance_dir.join(raw))
    }
}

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
