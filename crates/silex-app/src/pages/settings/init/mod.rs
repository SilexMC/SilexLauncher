//! 全局设置页控件初始化与状态订阅绑定。

mod download_appearance;
mod runtime;

use gpui_kit::component::IndexPath;
use gpui_kit::component::select::{SearchableVec, SelectState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{AppContext, Context, Entity, SharedString, Window};

use crate::pages::settings::{SettingsPage, SettingsSection, storage};
use crate::state::AppState;
use crate::state::instances::resources::maintenance as res_maintenance;

pub(super) type StringSelect = Entity<SelectState<SearchableVec<SharedString>>>;

pub(super) fn new_select(
    items: &[impl AsRef<str>],
    selected: usize,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> StringSelect {
    let list: Vec<SharedString> = items
        .iter()
        .map(|s| SharedString::from(s.as_ref().to_owned()))
        .collect();
    cx.new(|cx| {
        SelectState::new(
            SearchableVec::new(list),
            Some(IndexPath::new(selected)),
            window,
            cx,
        )
    })
}

pub(super) fn new_slider(
    min: f32,
    max: f32,
    default: f32,
    cx: &mut Context<SettingsPage>,
) -> Entity<SliderState> {
    cx.new(|_| {
        SliderState::new()
            .min(min)
            .max(max)
            .step(0.0)
            .default_value(default)
    })
}

pub(super) fn slider_value(event: &SliderEvent) -> f32 {
    match event {
        SliderEvent::Change(v) | SliderEvent::Release(v) => v.start(),
    }
}

impl SettingsPage {
    /// 构造全局设置页实体并从当前全局状态初始化各控件。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (mirror, launch, auto_game_language, locale, versions, resources) = {
            let app = cx.global::<AppState>();
            (
                app.config.mirror.clone(),
                app.config.launch.clone(),
                app.config.auto_game_language,
                app.locale,
                app.instances.clone(),
                app.resources.clone(),
            )
        };

        let (dl, file_src_sub) = download_appearance::init_download_controls(&mirror, window, cx);
        let (accent_select, backdrop_select, backdrop_opacity_slider, appearance_subs) =
            download_appearance::init_appearance_controls(window, cx);
        let (rt, runtime_subs) = runtime::init_runtime_controls(locale, &launch, window, cx);

        let ver_sub = cx.observe(&versions, |_, _, cx| cx.notify());
        let res_sub = cx.observe(&resources, |_, _, cx| cx.notify());
        res_maintenance::refresh_library_stats(cx);
        let remote_cache_loading = storage::spawn_remote_cache_stats_task(cx.entity(), cx);

        let mut subscriptions = vec![ver_sub, res_sub, file_src_sub];
        subscriptions.extend(appearance_subs);
        subscriptions.extend(runtime_subs);

        Self {
            section: SettingsSection::General,
            diagnostic_log: false,
            remote_cache_stats: None,
            remote_cache_loading,
            remote_cache_clearing: false,
            mirror_url_input: dl.mirror_url_input,
            mirror_fallback_official: dl.mirror_fallback_official,
            file_source_select: dl.file_source_select,
            version_list_source_select: dl.version_list_source_select,
            auto_select_new_instance: true,
            community_source_select: dl.community_source_select,
            community_format_select: dl.community_format_select,
            mod_list_style_select: dl.mod_list_style_select,
            language_select: rt.language_select,
            auto_game_language,
            memory_auto: launch.memory_auto,
            memory_max_mb: launch.memory_max_mb,
            memory_min_mb: launch.memory_min_mb,
            sys_memory: silex_core::platform::memory::probe_system_memory(),
            sys_memory_updated_at: std::time::Instant::now(),
            xmx_slider: rt.xmx_slider,
            xms_slider: rt.xms_slider,
            window_size_select: rt.window_size_select,
            window_size_custom: rt.window_size_custom,
            window_width_input: rt.window_width_input,
            window_height_input: rt.window_height_input,
            launcher_visibility_select: rt.launcher_visibility_select,
            custom_info_input: rt.custom_info_input,
            jvm_args_input: rt.jvm_args_input,
            game_args_input: rt.game_args_input,
            pre_launch_cmd_input: rt.pre_launch_cmd_input,
            launch_options_open: false,
            advanced_launch_open: false,
            java_auto: true,
            java_mode_select: rt.java_mode_select,
            selected_java_path: None,
            follow_system_theme: false,
            accent_select,
            backdrop_select,
            backdrop_opacity_slider,
            _subscriptions: subscriptions,
        }
    }
}
