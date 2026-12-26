//! 版本与实例管理页（正方形磁贴网格 + 四标签实例详情视图 + 外部导入面板）。
//!
//! 严格对照冻结原型 `DesignPrototype/src/pages/versions.ts` 与 `docs/specs/ui-design.md` 实现，
//! 所有文本输入使用 `gpui_kit::component::input::{Input, InputState}` 保障 Windows 中文 IME。

mod content;
mod detail;
mod export_tab;
mod grid;
mod import_panel;
mod settings;
mod worlds_tab;

use std::path::PathBuf;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyElement, AppContext, Context, Entity, IntoElement, ObjectFit, Render, Styled,
    StyledImage as _, Subscription, Window, img, px,
};
use rust_i18n::t;
use silex_content::modpack::ExportIncludeOptions;
use silex_core::instance::{InstanceRecord, LoaderKind};

use crate::components::{PixelBlock, PixelBlockKind};
use crate::state::AppState;
use crate::state::instances::helpers::resolve_instance_icon_path;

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

impl InstancesPage {
    /// 构造实例管理页实体并绑定原生搜索与设置表单输入状态。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("versions.search").to_string()));
        let content_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("versions.content_search").to_string())
        });
        let worlds_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索世界..."));
        let library_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("versions.library_search").to_string())
        });
        let rename_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("versions.rename_placeholder").to_string())
        });
        let duplicate_name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("versions.duplicate_placeholder").to_string())
        });
        let min_mem_input = cx.new(|cx| InputState::new(window, cx).placeholder("512"));
        let max_mem_input = cx.new(|cx| InputState::new(window, cx).placeholder("2048"));
        let win_w_input = cx.new(|cx| InputState::new(window, cx).placeholder("854"));
        let win_h_input = cx.new(|cx| InputState::new(window, cx).placeholder("480"));
        let jvm_args_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("versions.custom_jvm_placeholder").to_string())
        });
        let import_name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("versions.import_name_placeholder").to_string())
        });
        let import_mc_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("versions.import_mc_placeholder").to_string())
        });
        let import_loader_ver_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("versions.import_loader_ver_placeholder").to_string())
        });
        let export_name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("versions.export_name").to_string())
        });
        let export_version_input = cx.new(|cx| InputState::new(window, cx).placeholder("1.0.0"));
        let export_summary_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("versions.export_summary_placeholder").to_string())
        });

        let versions = cx.global::<AppState>().instances.clone();
        let resources = cx.global::<AppState>().resources.clone();
        let worlds = cx.global::<AppState>().worlds.clone();
        let versions_sub = cx.observe(&versions, |_, _, cx| cx.notify());
        let resources_sub = cx.observe(&resources, |_, _, cx| cx.notify());
        let worlds_sub = cx.observe(&worlds, |_, _, cx| cx.notify());
        let search_sub = cx.subscribe(&search_input, |_, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value().to_string();
                let versions = cx.global::<AppState>().instances.clone();
                versions.update(cx, |s, cx| s.set_search(query, cx));
            }
        });
        let content_search_sub =
            cx.subscribe(&content_search_input, |_, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let query = input.read(cx).value().to_string();
                    let resources = cx.global::<AppState>().resources.clone();
                    resources.update(cx, |s, cx| s.set_search(query, cx));
                }
            });
        let library_search_sub =
            cx.subscribe(&library_search_input, |_, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let query = input.read(cx).value().to_string();
                    let resources = cx.global::<AppState>().resources.clone();
                    resources.update(cx, |s, cx| s.set_library_search(query, cx));
                }
            });
        let worlds_search_sub = cx.subscribe(&worlds_search_input, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let export_ver_sub = cx.subscribe(&export_version_input, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let rename_sub = cx.subscribe(&rename_input, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let min_mem_sub = cx.subscribe(&min_mem_input, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let max_mem_sub = cx.subscribe(&max_mem_input, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let win_w_sub = cx.subscribe(&win_w_input, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let win_h_sub = cx.subscribe(&win_h_input, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let jvm_args_sub = cx.subscribe(&jvm_args_input, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });

        Self {
            search_input,
            content_search_input,
            worlds_search_input,
            library_search_input,
            rename_input,
            duplicate_name_input,
            min_mem_input,
            max_mem_input,
            win_w_input,
            win_h_input,
            jvm_args_input,
            import_name_input,
            import_mc_input,
            import_loader_ver_input,
            export_name_input,
            export_version_input,
            export_summary_input,
            draft: SettingsFormDraft::default(),
            import_draft: ImportFormDraft::default(),
            export_draft: ExportFormDraft::default(),
            _subscriptions: vec![
                versions_sub,
                resources_sub,
                worlds_sub,
                search_sub,
                content_search_sub,
                worlds_search_sub,
                library_search_sub,
                export_ver_sub,
                rename_sub,
                min_mem_sub,
                max_mem_sub,
                win_w_sub,
                win_h_sub,
                jvm_args_sub,
            ],
        }
    }

    /// 当进入新的实例详情页时，将其清单与 `InstanceConfig` 同步至表单草稿与输入框。
    fn sync_draft_if_needed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editing = cx
            .global::<AppState>()
            .instances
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
        let resources = cx.global::<AppState>().resources.clone();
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
    fn sync_export_defaults_if_needed(&mut self, inst: &InstanceRecord, cx: &mut Context<Self>) {
        if self.export_draft.counts_synced_instance_id.as_deref()
            == Some(inst.manifest.id.as_str())
        {
            return;
        }
        let res = cx.global::<AppState>().resources.read(cx);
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

impl Render for InstancesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
