//! 版本与实例管理页（正方形磁贴网格 + 四标签实例详情视图 + 外部导入面板）。
//!
//! 严格对照冻结原型 `DesignPrototype/src/pages/versions.ts` 与 `docs/reference/specs/ui-design.md` 实现，
//! 所有文本输入使用 `gpui_kit::component::input::{Input, InputState}` 保障 Windows 中文 IME。

mod content;
mod detail;
mod drafts;
mod export_tab;
mod grid;
mod import_panel;
mod init;
mod settings;
mod worlds_tab;

use gpui_kit::component::input::InputState;
use gpui_kit::{
    AnyElement, Context, Entity, IntoElement, ObjectFit, Render, Styled, StyledImage as _,
    Subscription, Window, img, px,
};
use silex_core::instance::InstanceRecord;

use crate::components::{PixelBlock, PixelBlockKind};
use crate::i18n::AppLocale;
use crate::state::AppState;
use crate::state::instances::helpers::resolve_instance_icon_path;

pub(crate) use drafts::{ExportFormDraft, ImportFormDraft, ImportMode, SettingsFormDraft};

/// 持有原生输入状态的实例管理页视图实体。
pub(crate) struct InstancesPage {
    pub(crate) search_input: Entity<InputState>,
    pub(crate) content_search_input: Entity<InputState>,
    pub(crate) worlds_search_input: Entity<InputState>,
    pub(crate) library_search_input: Entity<InputState>,
    pub(crate) rename_input: Entity<InputState>,
    pub(crate) duplicate_name_input: Entity<InputState>,
    pub(crate) min_mem_input: Entity<InputState>,
    pub(crate) max_mem_input: Entity<InputState>,
    pub(crate) win_w_input: Entity<InputState>,
    pub(crate) win_h_input: Entity<InputState>,
    pub(crate) jvm_args_input: Entity<InputState>,
    pub(crate) import_name_input: Entity<InputState>,
    pub(crate) import_mc_input: Entity<InputState>,
    pub(crate) import_loader_ver_input: Entity<InputState>,
    pub(crate) export_name_input: Entity<InputState>,
    pub(crate) export_version_input: Entity<InputState>,
    pub(crate) export_summary_input: Entity<InputState>,
    pub(crate) draft: SettingsFormDraft,
    pub(crate) import_draft: ImportFormDraft,
    pub(crate) export_draft: ExportFormDraft,
    last_locale: AppLocale,
    _subscriptions: Vec<Subscription>,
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

impl Render for InstancesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_locale_placeholders(window, cx);
        self.sync_draft_if_needed(window, cx);

        let editing = cx
            .global::<AppState>()
            .instances
            .read(cx)
            .editing_instance()
            .cloned();

        if let Some(inst) = editing {
            self.sync_export_defaults_if_needed(&inst, cx);
            detail::render_instance_detail(self, &inst, cx).into_any_element()
        } else {
            grid::render_instance_grid(self, window, cx).into_any_element()
        }
    }
}
