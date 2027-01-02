//! 实例管理页表单草稿结构体及与当前实例的同步/重置方法。

use std::path::PathBuf;

use gpui_kit::component::input::InputState;
use gpui_kit::{Context, Entity, SharedString, Task, Window};
use rust_i18n::t;
use silex_content::modpack::{ExportFormat, ExportIncludeOptions};
use silex_content::store::{ExternalLayoutKind, ExternalVersionCandidate};
use silex_core::instance::InstanceRecord;

use crate::features::instances::InstancesPage;
use crate::features::instances::core::helpers::suggest_unique_duplicate_name;

/// 实例网格与详情各子标签的搜索输入框集合。
pub(in crate::features::instances) struct SearchInputs {
    pub(in crate::features::instances) instances: Entity<InputState>,
    pub(in crate::features::instances) content: Entity<InputState>,
    pub(in crate::features::instances) worlds: Entity<InputState>,
    pub(in crate::features::instances) library: Entity<InputState>,
}

/// 实例设置标签页的原生输入框与表单草稿组合状态。
pub(in crate::features::instances) struct SettingsFormState {
    pub(in crate::features::instances) rename_input: Entity<InputState>,
    pub(in crate::features::instances) duplicate_name_input: Entity<InputState>,
    pub(in crate::features::instances) min_mem_input: Entity<InputState>,
    pub(in crate::features::instances) max_mem_input: Entity<InputState>,
    pub(in crate::features::instances) win_w_input: Entity<InputState>,
    pub(in crate::features::instances) win_h_input: Entity<InputState>,
    pub(in crate::features::instances) jvm_args_input: Entity<InputState>,
    pub(in crate::features::instances) draft: SettingsFormDraft,
}

/// 外部实例导入面板的原生输入框与表单草稿组合状态。
pub(in crate::features::instances) struct ImportPanelState {
    pub(in crate::features::instances) name_input: Entity<InputState>,
    pub(in crate::features::instances) draft: ImportFormDraft,
    /// 当前在途的外部目录只读探测任务（丢弃即自动取消旧探测）。
    pub(in crate::features::instances) probe_task: Option<Task<()>>,
}

/// `.mrpack` 导出标签页的原生输入框与表单草稿组合状态。
pub(in crate::features::instances) struct ExportPanelState {
    pub(in crate::features::instances) name_input: Entity<InputState>,
    pub(in crate::features::instances) version_input: Entity<InputState>,
    pub(in crate::features::instances) summary_input: Entity<InputState>,
    pub(in crate::features::instances) draft: ExportFormDraft,
}

/// 外部实例导入模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::features::instances) enum ImportMode {
    /// 导入 `.mrpack` 整合包文件。
    #[default]
    Mrpack,
    /// 导入 `.minecraft` / PCL / HMCL 目录。
    ExternalDir,
}

/// 外部游戏目录异步只读探测状态。
#[derive(Debug, Clone, Default)]
pub(in crate::features::instances) enum ExternalDirProbeState {
    /// 尚未选择外部目录。
    #[default]
    Idle,
    /// 正在后台异步探测目录结构与版本元数据。
    Probing,
    /// 已识别出唯一可导入目标。
    Ready {
        layout: ExternalLayoutKind,
        candidate: ExternalVersionCandidate,
    },
    /// 识别出包含多个有效版本的 `.minecraft` 目录，需从紧凑列表中选择目标版本。
    MultiVersion {
        layout: ExternalLayoutKind,
        candidates: Vec<ExternalVersionCandidate>,
        selected_index: usize,
    },
    /// 目录不包含可识别的外部启动器或 Minecraft 版本元数据。
    Unrecognized,
    /// 探测过程发生错误。
    Error(String),
}

impl ExternalDirProbeState {
    /// 返回当前已就绪的选中版本候选及布局类型。
    pub(in crate::features::instances) fn selected_target(
        &self,
    ) -> Option<(ExternalLayoutKind, &ExternalVersionCandidate)> {
        match self {
            Self::Ready { layout, candidate } => Some((*layout, candidate)),
            Self::MultiVersion {
                layout,
                candidates,
                selected_index,
            } => candidates.get(*selected_index).map(|c| (*layout, c)),
            _ => None,
        }
    }
}

/// 外部实例导入面板表单草稿。
#[derive(Debug, Clone, Default)]
pub(in crate::features::instances) struct ImportFormDraft {
    /// 是否展开导入面板。
    pub(in crate::features::instances) open: bool,
    /// 当前选择的导入模式。
    pub(in crate::features::instances) mode: ImportMode,
    /// 用户选择的源文件或源目录路径。
    pub(in crate::features::instances) source_path: Option<PathBuf>,
    /// 外部目录模式的异步探测状态。
    pub(in crate::features::instances) probe: ExternalDirProbeState,
}

/// 实例导出整合包表单草稿。
#[derive(Debug, Clone)]
pub(in crate::features::instances) struct ExportFormDraft {
    /// 目标导出格式（默认 Silex 整合包 `.zip`）。
    pub(in crate::features::instances) format: ExportFormat,
    /// 导出包含内容开关。
    pub(in crate::features::instances) include: ExportIncludeOptions,
    /// 是否将当前启动器单份可执行文件一并打包进 Silex 整合包（仅 Silex 格式生效）。
    pub(in crate::features::instances) bundle_launcher: bool,
    /// 是否联网通过 Modrinth SHA-512 批量反查自动瘦身。
    pub(in crate::features::instances) resolve_modrinth_online: bool,
    /// 已根据实例实际资源数量应用过默认勾选状态的实例 ID。
    pub(in crate::features::instances) counts_synced_instance_id: Option<String>,
}

impl Default for ExportFormDraft {
    fn default() -> Self {
        Self {
            format: ExportFormat::SilexZip,
            include: ExportIncludeOptions::default(),
            bundle_launcher: true,
            resolve_modrinth_online: true,
            counts_synced_instance_id: None,
        }
    }
}

/// 实例设置表单的本地草稿状态（与当前选中详情实例同步）。
#[derive(Debug, Clone, Default)]
pub(in crate::features::instances) struct SettingsFormDraft {
    /// 已同步的实例 ID（用于切换实例时重置输入态）。
    pub(in crate::features::instances) synced_instance_id: Option<String>,
    /// 是否启用手动指定 Java。
    pub(in crate::features::instances) manual_java: bool,
    /// 手动指定的 Java 路径。
    pub(in crate::features::instances) java_path: Option<PathBuf>,
    /// 硬链接复制实例时是否一并复制 `saves/` 存档。
    pub(in crate::features::instances) duplicate_include_saves: bool,
    /// 复制实例确认弹窗是否处于展开状态（受控状态）。
    pub(in crate::features::instances) duplicate_popover_open: bool,
}

impl InstancesPage {
    /// 当进入新的实例详情页时，将其清单与 `InstanceConfig` 同步至表单草稿与输入框。
    pub(super) fn sync_draft_if_needed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prepared = {
            let store = crate::features::instances::InstanceStoreGlobal::entity(cx).read(cx);
            let Some(inst) = store.editing_instance() else {
                self.settings.draft.synced_instance_id = None;
                return;
            };
            if self.settings.draft.synced_instance_id.as_deref() == Some(inst.manifest.id.as_str())
            {
                return;
            }
            let cfg = &inst.manifest.overrides;
            let base_default = t!(
                "versions.duplicate_default_name",
                name = inst.manifest.name.as_str()
            )
            .to_string();
            let existing_names: Vec<&str> = store
                .instances
                .iter()
                .map(|item| item.manifest.name.as_str())
                .collect();
            let dup_default = suggest_unique_duplicate_name(&base_default, &existing_names);
            (
                inst.manifest.id.clone(),
                SharedString::new(&inst.manifest.name),
                dup_default,
                cfg.java_path.clone(),
                cfg.min_memory_mb.map(|v| v.to_string()).unwrap_or_default(),
                cfg.max_memory_mb.map(|v| v.to_string()).unwrap_or_default(),
                cfg.window_width.map(|v| v.to_string()).unwrap_or_default(),
                cfg.window_height.map(|v| v.to_string()).unwrap_or_default(),
                cfg.custom_jvm_args.join(" "),
            )
        };

        let (id, inst_name, dup_default, java_path, min_str, max_str, w_str, h_str, jvm_str) =
            prepared;
        self.settings.draft = SettingsFormDraft {
            synced_instance_id: Some(id),
            manual_java: java_path.is_some(),
            java_path,
            duplicate_include_saves: false,
            duplicate_popover_open: false,
        };
        self.export_panel.draft = ExportFormDraft::default();

        self.search
            .content
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.search
            .worlds
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.search
            .library
            .update(cx, |s, cx| s.set_value("", window, cx));
        let resources = crate::features::instances::ResourcesStoreGlobal::entity(cx);
        resources.update(cx, |s, cx| {
            s.set_search("", cx);
            s.set_library_search("", cx);
            s.set_library_drawer(false, cx);
        });
        self.settings
            .rename_input
            .update(cx, |s, cx| s.set_value(inst_name.clone(), window, cx));
        self.settings
            .duplicate_name_input
            .update(cx, |s, cx| s.set_value(dup_default, window, cx));
        self.export_panel
            .name_input
            .update(cx, |s, cx| s.set_value(inst_name, window, cx));
        self.export_panel
            .version_input
            .update(cx, |s, cx| s.set_value("1.0.0", window, cx));
        self.export_panel
            .summary_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.settings
            .min_mem_input
            .update(cx, |s, cx| s.set_value(min_str, window, cx));
        self.settings
            .max_mem_input
            .update(cx, |s, cx| s.set_value(max_str, window, cx));
        self.settings
            .win_w_input
            .update(cx, |s, cx| s.set_value(w_str, window, cx));
        self.settings
            .win_h_input
            .update(cx, |s, cx| s.set_value(h_str, window, cx));
        self.settings
            .jvm_args_input
            .update(cx, |s, cx| s.set_value(jvm_str, window, cx));
    }

    /// 将设置表单重置为当前实例清单中的已保存值。
    pub(in crate::features::instances) fn reset_settings_form(
        &mut self,
        inst: &InstanceRecord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cfg = &inst.manifest.overrides;
        self.settings.draft.manual_java = cfg.java_path.is_some();
        self.settings.draft.java_path = cfg.java_path.clone();

        let min_str = cfg.min_memory_mb.map(|v| v.to_string()).unwrap_or_default();
        let max_str = cfg.max_memory_mb.map(|v| v.to_string()).unwrap_or_default();
        let w_str = cfg.window_width.map(|v| v.to_string()).unwrap_or_default();
        let h_str = cfg.window_height.map(|v| v.to_string()).unwrap_or_default();
        let jvm_str = cfg.custom_jvm_args.join(" ");
        let inst_name = SharedString::new(&inst.manifest.name);

        self.settings
            .rename_input
            .update(cx, |s, cx| s.set_value(inst_name, window, cx));
        self.settings
            .min_mem_input
            .update(cx, |s, cx| s.set_value(min_str, window, cx));
        self.settings
            .max_mem_input
            .update(cx, |s, cx| s.set_value(max_str, window, cx));
        self.settings
            .win_w_input
            .update(cx, |s, cx| s.set_value(w_str, window, cx));
        self.settings
            .win_h_input
            .update(cx, |s, cx| s.set_value(h_str, window, cx));
        self.settings
            .jvm_args_input
            .update(cx, |s, cx| s.set_value(jvm_str, window, cx));
        cx.notify();
    }

    /// 当实例资源列表加载完毕后，将数量为 0 的资源分类默认取消勾选，避免空内容亮起选中态。
    pub(super) fn sync_export_defaults_if_needed(
        &mut self,
        inst: &InstanceRecord,
        cx: &mut Context<Self>,
    ) {
        if self.export_panel.draft.counts_synced_instance_id.as_deref()
            == Some(inst.manifest.id.as_str())
        {
            return;
        }
        let res = crate::features::instances::ResourcesStoreGlobal::entity(cx).read(cx);
        if res.active.syncing {
            return;
        }
        let items = &res.active.items;
        let count_enabled = |target: silex_content::store::ResourceKind| {
            items
                .iter()
                .filter(|v| v.reference.kind == target && v.reference.enabled)
                .count()
        };
        let mods = count_enabled(silex_content::store::ResourceKind::Mod);
        let resourcepacks = count_enabled(silex_content::store::ResourceKind::ResourcePack);
        let shaderpacks = count_enabled(silex_content::store::ResourceKind::ShaderPack);
        let tacz = res.active.export_probe.tacz_pack_count;

        self.export_panel.draft.include.content.mods = mods > 0;
        self.export_panel.draft.include.include_disabled = false;
        self.export_panel.draft.include.include_servers = false;
        self.export_panel.draft.include.content.resourcepacks = resourcepacks > 0;
        self.export_panel.draft.include.content.shaderpacks = shaderpacks > 0;
        self.export_panel.draft.include.include_tacz = tacz > 0;
        self.export_panel.draft.counts_synced_instance_id = Some(inst.manifest.id.clone());
    }
}
