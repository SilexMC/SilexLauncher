//! 实例管理页实体初始化与输入变化通知订阅绑定。

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext, Context, Entity, Subscription, Window};
use rust_i18n::t;

use crate::app::AppState;
use crate::features::instances::{
    ExportFormDraft, ExportPanelState, ImportFormDraft, ImportPanelState, InstancesPage,
    SearchInputs, SettingsFormDraft, SettingsFormState,
};

/// 订阅输入框文本变化事件并触发当前视图重绘。
fn subscribe_notify_on_change(
    input: &Entity<InputState>,
    cx: &mut Context<InstancesPage>,
) -> Subscription {
    cx.subscribe(input, |_, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            cx.notify();
        }
    })
}

impl InstancesPage {
    /// 构造实例管理页实体并绑定原生搜索与设置表单输入状态。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("versions.search").to_string()));
        let content_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("versions.content_search").to_string())
        });
        let worlds_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("versions.worlds_search").to_string())
        });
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

        let versions = crate::features::instances::InstanceStoreGlobal::entity(cx).clone();
        let resources = crate::features::instances::ResourcesStoreGlobal::entity(cx).clone();
        let worlds = crate::features::instances::WorldsStoreGlobal::entity(cx).clone();
        let versions_sub = cx.observe(&versions, |_, _, cx| cx.notify());
        let resources_sub = cx.observe(&resources, |_, _, cx| cx.notify());
        let worlds_sub = cx.observe(&worlds, |_, _, cx| cx.notify());
        let search_sub = cx.subscribe(&search_input, |_, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value().to_string();
                let versions = crate::features::instances::InstanceStoreGlobal::entity(cx).clone();
                versions.update(cx, |s, cx| s.set_search(query, cx));
            }
        });
        let content_search_sub =
            cx.subscribe(&content_search_input, |_, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let query = input.read(cx).value().to_string();
                    let resources =
                        crate::features::instances::ResourcesStoreGlobal::entity(cx).clone();
                    resources.update(cx, |s, cx| s.set_search(query, cx));
                }
            });
        let library_search_sub =
            cx.subscribe(&library_search_input, |_, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let query = input.read(cx).value().to_string();
                    let resources =
                        crate::features::instances::ResourcesStoreGlobal::entity(cx).clone();
                    resources.update(cx, |s, cx| s.set_library_search(query, cx));
                }
            });

        let subscriptions = vec![
            versions_sub,
            resources_sub,
            worlds_sub,
            search_sub,
            content_search_sub,
            subscribe_notify_on_change(&worlds_search_input, cx),
            library_search_sub,
            subscribe_notify_on_change(&export_version_input, cx),
            subscribe_notify_on_change(&rename_input, cx),
            subscribe_notify_on_change(&min_mem_input, cx),
            subscribe_notify_on_change(&max_mem_input, cx),
            subscribe_notify_on_change(&win_w_input, cx),
            subscribe_notify_on_change(&win_h_input, cx),
            subscribe_notify_on_change(&jvm_args_input, cx),
        ];

        Self {
            search: SearchInputs {
                instances: search_input,
                content: content_search_input,
                worlds: worlds_search_input,
                library: library_search_input,
            },
            settings: SettingsFormState {
                rename_input,
                duplicate_name_input,
                min_mem_input,
                max_mem_input,
                win_w_input,
                win_h_input,
                jvm_args_input,
                draft: SettingsFormDraft::default(),
            },
            import_panel: ImportPanelState {
                name_input: import_name_input,
                mc_input: import_mc_input,
                loader_ver_input: import_loader_ver_input,
                draft: ImportFormDraft::default(),
            },
            export_panel: ExportPanelState {
                name_input: export_name_input,
                version_input: export_version_input,
                summary_input: export_summary_input,
                draft: ExportFormDraft::default(),
            },
            last_locale: cx.global::<AppState>().locale,
            _subscriptions: subscriptions,
        }
    }

    /// 当界面语言热切换时，同步刷新实例页全部国际化输入框的 placeholder 文本。
    pub(in crate::features::instances) fn sync_locale_placeholders(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let locale = cx.global::<AppState>().locale;
        if self.last_locale == locale {
            return;
        }
        self.last_locale = locale;
        for (input, text) in [
            (&self.search.instances, t!("versions.search").to_string()),
            (
                &self.search.content,
                t!("versions.content_search").to_string(),
            ),
            (
                &self.search.worlds,
                t!("versions.worlds_search").to_string(),
            ),
            (
                &self.search.library,
                t!("versions.library_search").to_string(),
            ),
            (
                &self.settings.rename_input,
                t!("versions.rename_placeholder").to_string(),
            ),
            (
                &self.settings.duplicate_name_input,
                t!("versions.duplicate_placeholder").to_string(),
            ),
            (
                &self.settings.jvm_args_input,
                t!("versions.custom_jvm_placeholder").to_string(),
            ),
            (
                &self.import_panel.name_input,
                t!("versions.import_name_placeholder").to_string(),
            ),
            (
                &self.import_panel.mc_input,
                t!("versions.import_mc_placeholder").to_string(),
            ),
            (
                &self.import_panel.loader_ver_input,
                t!("versions.import_loader_ver_placeholder").to_string(),
            ),
            (
                &self.export_panel.name_input,
                t!("versions.export_name").to_string(),
            ),
            (
                &self.export_panel.summary_input,
                t!("versions.export_summary_placeholder").to_string(),
            ),
        ] {
            input.update(cx, |s, cx| s.set_placeholder(text, window, cx));
        }
    }
}
