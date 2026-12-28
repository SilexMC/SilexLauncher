//! 实例管理页表单草稿结构体及与当前实例的同步/重置方法。

use std::path::PathBuf;

use gpui_kit::{Context, Window};
use rust_i18n::t;
use silex_content::modpack::ExportIncludeOptions;
use silex_core::instance::{InstanceRecord, LoaderKind};

use crate::features::instances::InstancesPage;

/// 外部实例导入模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ImportMode {
    /// 导入 `.mrpack` 整合包文件。
    #[default]
    Mrpack,
    /// 导入 `.minecraft` / PCL / HMCL 目录。
    ExternalDir,
}

/// 外部实例导入面板表单草稿。
#[derive(Debug, Clone)]
pub(crate) struct ImportFormDraft {
    /// 是否展开导入面板。
    pub(crate) open: bool,
    /// 当前选择的导入模式。
    pub(crate) mode: ImportMode,
    /// 用户选择的源文件或源目录路径。
    pub(crate) source_path: Option<PathBuf>,
    /// 外部目录导入时指定的 Mod Loader 类型。
    pub(crate) loader_kind: LoaderKind,
    /// 外部目录导入时是否包含 `saves/` 存档。
    pub(crate) include_saves: bool,
}

impl Default for ImportFormDraft {
    fn default() -> Self {
        Self {
            open: false,
            mode: ImportMode::Mrpack,
            source_path: None,
            loader_kind: LoaderKind::Vanilla,
            include_saves: true,
        }
    }
}

/// 实例导出 `.mrpack` 表单草稿。
#[derive(Debug, Clone)]
pub(crate) struct ExportFormDraft {
    /// 导出包含内容开关。
    pub(crate) include: ExportIncludeOptions,
    /// 是否联网通过 Modrinth SHA-512 批量反查自动瘦身。
    pub(crate) resolve_modrinth_online: bool,
    /// 已根据实例实际资源数量应用过默认勾选状态的实例 ID。
    pub(crate) counts_synced_instance_id: Option<String>,
}

impl Default for ExportFormDraft {
    fn default() -> Self {
        Self {
            include: ExportIncludeOptions::default(),
            resolve_modrinth_online: true,
            counts_synced_instance_id: None,
        }
    }
}

/// 实例设置表单的本地草稿状态（与当前选中详情实例同步）。
#[derive(Debug, Clone, Default)]
pub(crate) struct SettingsFormDraft {
    /// 已同步的实例 ID（用于切换实例时重置输入态）。
    pub(crate) synced_instance_id: Option<String>,
    /// 是否启用手动指定 Java。
    pub(crate) manual_java: bool,
    /// 手动指定的 Java 路径。
    pub(crate) java_path: Option<PathBuf>,
    /// 硬链接复制实例时是否一并复制 `saves/` 存档。
    pub(crate) duplicate_include_saves: bool,
}

impl InstancesPage {
    /// 当进入新的实例详情页时，将其清单与 `InstanceConfig` 同步至表单草稿与输入框。
    pub(super) fn sync_draft_if_needed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editing = crate::features::instances::InstanceStoreGlobal::entity(cx)
            .read(cx)
            .editing_instance()
            .cloned();

        let Some(inst) = editing else {
            self.draft.synced_instance_id = None;
            return;
        };

        if self.draft.synced_instance_id.as_deref() == Some(inst.manifest.id.as_str()) {
            return;
        }

        let cfg = &inst.manifest.overrides;
        self.draft = SettingsFormDraft {
            synced_instance_id: Some(inst.manifest.id.clone()),
            manual_java: cfg.java_path.is_some(),
            java_path: cfg.java_path.clone(),
            duplicate_include_saves: false,
        };
        self.export_draft = ExportFormDraft::default();

        let min_str = cfg.min_memory_mb.map(|v| v.to_string()).unwrap_or_default();
        let max_str = cfg.max_memory_mb.map(|v| v.to_string()).unwrap_or_default();
        let w_str = cfg.window_width.map(|v| v.to_string()).unwrap_or_default();
        let h_str = cfg.window_height.map(|v| v.to_string()).unwrap_or_default();
        let jvm_str = cfg.custom_jvm_args.join(" ");
        let inst_name = inst.manifest.name.clone();
        let dup_default = t!("versions.duplicate_default_name", name = inst_name).to_string();

        self.content_search_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.worlds_search_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.library_search_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        let resources = crate::features::instances::ResourcesStoreGlobal::entity(cx).clone();
        resources.update(cx, |s, cx| {
            s.set_search("", cx);
            s.set_library_search("", cx);
            s.set_library_drawer(false, cx);
        });
        self.rename_input
            .update(cx, |s, cx| s.set_value(inst_name.clone(), window, cx));
        self.duplicate_name_input
            .update(cx, |s, cx| s.set_value(dup_default, window, cx));
        self.export_name_input
            .update(cx, |s, cx| s.set_value(inst_name, window, cx));
        self.export_version_input
            .update(cx, |s, cx| s.set_value("1.0.0", window, cx));
        self.export_summary_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.min_mem_input
            .update(cx, |s, cx| s.set_value(min_str, window, cx));
        self.max_mem_input
            .update(cx, |s, cx| s.set_value(max_str, window, cx));
        self.win_w_input
            .update(cx, |s, cx| s.set_value(w_str, window, cx));
        self.win_h_input
            .update(cx, |s, cx| s.set_value(h_str, window, cx));
        self.jvm_args_input
            .update(cx, |s, cx| s.set_value(jvm_str, window, cx));
    }

    /// 将设置表单重置为当前实例清单中的已保存值。
    pub(crate) fn reset_settings_form(
        &mut self,
        inst: &InstanceRecord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cfg = &inst.manifest.overrides;
        self.draft.manual_java = cfg.java_path.is_some();
        self.draft.java_path = cfg.java_path.clone();

        let min_str = cfg.min_memory_mb.map(|v| v.to_string()).unwrap_or_default();
        let max_str = cfg.max_memory_mb.map(|v| v.to_string()).unwrap_or_default();
        let w_str = cfg.window_width.map(|v| v.to_string()).unwrap_or_default();
        let h_str = cfg.window_height.map(|v| v.to_string()).unwrap_or_default();
        let jvm_str = cfg.custom_jvm_args.join(" ");
        let inst_name = inst.manifest.name.clone();

        self.rename_input
            .update(cx, |s, cx| s.set_value(inst_name, window, cx));
        self.min_mem_input
            .update(cx, |s, cx| s.set_value(min_str, window, cx));
        self.max_mem_input
            .update(cx, |s, cx| s.set_value(max_str, window, cx));
        self.win_w_input
            .update(cx, |s, cx| s.set_value(w_str, window, cx));
        self.win_h_input
            .update(cx, |s, cx| s.set_value(h_str, window, cx));
        self.jvm_args_input
            .update(cx, |s, cx| s.set_value(jvm_str, window, cx));
        cx.notify();
    }

    /// 当实例资源列表加载完毕后，将数量为 0 的资源分类默认取消勾选，避免空内容亮起选中态。
    pub(super) fn sync_export_defaults_if_needed(
        &mut self,
        inst: &InstanceRecord,
        cx: &mut Context<Self>,
    ) {
        if self.export_draft.counts_synced_instance_id.as_deref() == Some(inst.manifest.id.as_str())
        {
            return;
        }
        let res = crate::features::instances::ResourcesStoreGlobal::entity(cx).read(cx);
        if res.syncing {
            return;
        }
        let mods = res
            .items
            .iter()
            .filter(|v| matches!(v.reference.kind, silex_content::store::ResourceKind::Mod))
            .count();
        let disabled_mods = res
            .items
            .iter()
            .filter(|v| {
                matches!(v.reference.kind, silex_content::store::ResourceKind::Mod)
                    && !v.reference.enabled
            })
            .count();
        let resourcepacks = res
            .items
            .iter()
            .filter(|v| {
                matches!(
                    v.reference.kind,
                    silex_content::store::ResourceKind::ResourcePack
                )
            })
            .count();
        let shaderpacks = res
            .items
            .iter()
            .filter(|v| {
                matches!(
                    v.reference.kind,
                    silex_content::store::ResourceKind::ShaderPack
                )
            })
            .count();

        self.export_draft.include.mods = mods > 0;
        self.export_draft.include.include_disabled = disabled_mods > 0;
        self.export_draft.include.resourcepacks = resourcepacks > 0;
        self.export_draft.include.shaderpacks = shaderpacks > 0;
        self.export_draft.counts_synced_instance_id = Some(inst.manifest.id.clone());
    }
}
