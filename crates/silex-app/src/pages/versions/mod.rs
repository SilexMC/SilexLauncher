//! 版本与实例管理页（正方形磁贴网格 + 四标签实例详情视图）。
//!
//! 严格对照冻结原型 `DesignPrototype/src/pages/versions.ts` 与 `docs/specs/ui-design.md` 实现，
//! 所有文本输入使用 `gpui_kit::component::input::{Input, InputState}` 保障 Windows 中文 IME。

mod content;
mod detail;
mod grid;
mod settings_tab;
mod worlds_tab;

use std::path::PathBuf;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext, Context, Entity, IntoElement, Render, Subscription, Window};
use rust_i18n::t;
use silex_core::config::InstanceIsolationOverride;

use crate::state::AppState;

/// 实例设置表单的本地草稿状态（与当前选中详情实例同步）。
#[derive(Debug, Clone)]
pub(crate) struct SettingsFormDraft {
    /// 已同步的实例 ID（用于切换实例时重置输入态）。
    pub(crate) synced_instance_id: Option<String>,
    /// 单版本隔离覆写选项。
    pub(crate) isolation: InstanceIsolationOverride,
    /// 是否启用手动指定 Java。
    pub(crate) manual_java: bool,
    /// 手动指定的 Java 路径。
    pub(crate) java_path: Option<PathBuf>,
}

impl Default for SettingsFormDraft {
    fn default() -> Self {
        Self {
            synced_instance_id: None,
            isolation: InstanceIsolationOverride::Inherit,
            manual_java: false,
            java_path: None,
        }
    }
}

/// 持有原生输入状态的实例管理页视图实体。
pub(crate) struct VersionsPage {
    pub(crate) search_input: Entity<InputState>,
    pub(crate) content_search_input: Entity<InputState>,
    pub(crate) library_search_input: Entity<InputState>,
    pub(crate) min_mem_input: Entity<InputState>,
    pub(crate) max_mem_input: Entity<InputState>,
    pub(crate) win_w_input: Entity<InputState>,
    pub(crate) win_h_input: Entity<InputState>,
    pub(crate) jvm_args_input: Entity<InputState>,
    pub(crate) draft: SettingsFormDraft,
    _subscriptions: Vec<Subscription>,
}

impl VersionsPage {
    /// 构造实例管理页实体并绑定原生搜索与设置表单输入状态。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("versions.search").to_string()));
        let content_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("versions.content_search").to_string())
        });
        let library_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("versions.library_search").to_string())
        });
        let min_mem_input = cx.new(|cx| InputState::new(window, cx).placeholder("512"));
        let max_mem_input = cx.new(|cx| InputState::new(window, cx).placeholder("2048"));
        let win_w_input = cx.new(|cx| InputState::new(window, cx).placeholder("854"));
        let win_h_input = cx.new(|cx| InputState::new(window, cx).placeholder("480"));
        let jvm_args_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("versions.custom_jvm_placeholder").to_string())
        });

        let versions = cx.global::<AppState>().versions.clone();
        let resources = cx.global::<AppState>().resources.clone();
        let worlds = cx.global::<AppState>().worlds.clone();
        let versions_sub = cx.observe(&versions, |_, _, cx| cx.notify());
        let resources_sub = cx.observe(&resources, |_, _, cx| cx.notify());
        let worlds_sub = cx.observe(&worlds, |_, _, cx| cx.notify());
        let search_sub = cx.subscribe(&search_input, |_, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value().to_string();
                let versions = cx.global::<AppState>().versions.clone();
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

        Self {
            search_input,
            content_search_input,
            library_search_input,
            min_mem_input,
            max_mem_input,
            win_w_input,
            win_h_input,
            jvm_args_input,
            draft: SettingsFormDraft::default(),
            _subscriptions: vec![
                versions_sub,
                resources_sub,
                worlds_sub,
                search_sub,
                content_search_sub,
                library_search_sub,
            ],
        }
    }

    /// 当进入新的实例详情页时，将其 `InstanceConfig` 同步至表单草稿与输入框。
    fn sync_draft_if_needed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editing = cx
            .global::<AppState>()
            .versions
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
        let isolation = match cfg.isolation {
            InstanceIsolationOverride::ForceShared => InstanceIsolationOverride::Inherit,
            other => other,
        };
        self.draft = SettingsFormDraft {
            synced_instance_id: Some(inst.manifest.id.clone()),
            isolation,
            manual_java: cfg.java_path.is_some(),
            java_path: cfg.java_path.clone(),
        };

        let min_str = cfg.min_memory_mb.map(|v| v.to_string()).unwrap_or_default();
        let max_str = cfg.max_memory_mb.map(|v| v.to_string()).unwrap_or_default();
        let w_str = cfg.window_width.map(|v| v.to_string()).unwrap_or_default();
        let h_str = cfg.window_height.map(|v| v.to_string()).unwrap_or_default();
        let jvm_str = cfg.custom_jvm_args.join(" ");

        self.content_search_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.library_search_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        let resources = cx.global::<AppState>().resources.clone();
        resources.update(cx, |s, cx| {
            s.set_search("", cx);
            s.set_library_search("", cx);
            s.set_library_drawer(false, cx);
        });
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
}

impl Render for VersionsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_draft_if_needed(window, cx);

        let editing = cx
            .global::<AppState>()
            .versions
            .read(cx)
            .editing_instance()
            .cloned();

        if let Some(inst) = editing {
            detail::render_instance_detail(self, &inst, cx).into_any_element()
        } else {
            grid::render_instance_grid(self, window, cx).into_any_element()
        }
    }
}
