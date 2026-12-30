//! 全局设置页控件初始化与状态订阅绑定。

mod download_appearance;
mod runtime_controls;
mod runtime_form;

use gpui_kit::component::IndexPath;
use gpui_kit::component::select::{SearchableVec, SelectState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{AppContext, Context, Entity, SharedString, Window};
use rust_i18n::t;

use crate::app::AppState;
use crate::features::instances::resources::maintenance as res_maintenance;
use crate::features::settings::{
    DownloadSettingsState, GeneralSettingsState, JavaSettingsState, LanguageSettingsState,
    LaunchSettingsState, SettingsPage, SettingsSection, ThemeSettingsState, UpdaterSettingsState,
    storage,
};
use crate::ui::theme::{AccentId, WindowBackdropMode};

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
        let (config, locale, versions, resources, downloads) = {
            let app = cx.global::<AppState>();
            (
                app.config.clone(),
                app.locale,
                crate::features::instances::InstanceStoreGlobal::entity(cx),
                crate::features::instances::ResourcesStoreGlobal::entity(cx),
                crate::app::downloads::DownloadStoreGlobal::entity(cx),
            )
        };
        let launch = &config.launch;
        let auto_select_new_instance = config.auto_select_new_instance;

        let (dl, download_subs) = download_appearance::init_download_controls(&config, window, cx);
        let (accent_select, backdrop_select, backdrop_opacity_slider, appearance_subs) =
            download_appearance::init_appearance_controls(window, cx);
        let (rt, runtime_subs) = runtime_controls::init_runtime_controls(
            locale,
            config.game_language_sync,
            launch,
            &config.java,
            window,
            cx,
        );

        let ver_sub = cx.observe(&versions, |_, _, cx| cx.notify());
        let res_sub = cx.observe(&resources, |_, _, cx| cx.notify());
        let dl_sub = cx.observe(&downloads, |_, _, cx| cx.notify());
        res_maintenance::refresh_library_stats(cx);
        let remote_cache_loading = storage::spawn_remote_cache_stats_task(cx.entity(), cx);

        let mut subscriptions = vec![ver_sub, res_sub, dl_sub];
        subscriptions.extend(download_subs);
        subscriptions.extend(appearance_subs);
        subscriptions.extend(runtime_subs);

        Self {
            section: SettingsSection::General,
            general: GeneralSettingsState {
                diagnostic_log: config.diagnostic_log,
                remote_cache_stats: None,
                remote_cache_loading,
                remote_cache_clearing: false,
            },
            download: DownloadSettingsState {
                mirror_url_input: dl.mirror_url_input,
                mirror_fallback_official: dl.mirror_fallback_official,
                file_source_select: dl.file_source_select,
                version_list_source_select: dl.version_list_source_select,
                auto_select_new_instance,
                community_source_select: dl.community_source_select,
                community_format_select: dl.community_format_select,
                mod_list_style_select: dl.mod_list_style_select,
            },
            language: LanguageSettingsState {
                language_select: rt.language_select,
                game_language_sync_select: rt.game_language_sync_select,
            },
            launch: LaunchSettingsState {
                memory_auto: launch.memory_auto,
                memory_max_mb: launch.memory_max_mb,
                memory_min_mb: launch.memory_min_mb,
                sys_memory: silex_core::sys::memory::probe_system_memory(),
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
            },
            java: JavaSettingsState {
                java_auto: config.java.auto_select,
                java_mode_select: rt.java_mode_select,
                selected_java_path: config.java.selected_java_path,
                java_download_open: false,
                java_download_source: config.java.download_source,
                java_source_select: rt.java_source_select,
                java_highlighted_major: None,
            },
            theme: ThemeSettingsState {
                follow_system_theme: config.theme.follow_system,
                accent_select,
                backdrop_select,
                backdrop_opacity_slider,
            },
            updater: UpdaterSettingsState {
                state: crate::features::settings::update::UpdaterUiState::Idle,
                include_prerelease: config.update_include_prerelease.unwrap_or_else(|| {
                    silex_core::updater::SemVer::parse(env!("CARGO_PKG_VERSION"))
                        .is_some_and(|v| v.is_prerelease())
                }),
                cancel_token: None,
            },
            last_locale: locale,
            _subscriptions: subscriptions,
        }
    }

    /// 当界面语言热切换时，同步刷新设置页全部国际化输入框 placeholder 与下拉选项文案。
    pub(super) fn sync_locale_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let locale = cx.global::<AppState>().locale;
        if self.last_locale == locale {
            return;
        }
        self.last_locale = locale;

        self.sync_locale_placeholders(window, cx);
        self.sync_download_locale_selects(window, cx);
        self.sync_runtime_locale_selects(window, cx);
        self.sync_theme_locale_selects(window, cx);
    }

    /// 刷新设置页输入框的本地化占位提示。
    fn sync_locale_placeholders(&self, window: &mut Window, cx: &mut Context<Self>) {
        for (input, text) in [
            (
                &self.download.mirror_url_input,
                t!("settings.mirror_custom_placeholder").to_string(),
            ),
            (
                &self.launch.game_args_input,
                t!("settings.game_args_placeholder").to_string(),
            ),
            (
                &self.launch.pre_launch_cmd_input,
                t!("settings.pre_launch_cmd_placeholder").to_string(),
            ),
        ] {
            input.update(cx, |s, cx| s.set_placeholder(text, window, cx));
        }
    }

    /// 刷新下载源与社区展示相关下拉框的本地化选项文案。
    fn sync_download_locale_selects(&self, window: &mut Window, cx: &mut Context<Self>) {
        refresh_select(
            &self.download.file_source_select,
            &[
                t!("settings.dl_src_official_fallback"),
                t!("settings.dl_src_bmclapi_first"),
                t!("settings.dl_src_official_only"),
                t!("settings.dl_src_custom"),
            ],
            window,
            cx,
        );
        refresh_select(
            &self.download.version_list_source_select,
            &[
                t!("settings.dl_src_official_fallback"),
                t!("settings.dl_src_bmclapi_first"),
                t!("settings.dl_src_official_only"),
            ],
            window,
            cx,
        );
        refresh_select(
            &self.download.community_source_select,
            &[
                t!("settings.dl_community_src_fallback"),
                t!("settings.dl_community_src_mirror"),
                t!("settings.dl_community_src_official"),
            ],
            window,
            cx,
        );
        refresh_select(
            &self.download.community_format_select,
            &[
                t!("settings.dl_fmt_bracket_zh"),
                t!("settings.dl_fmt_original"),
                t!("settings.dl_fmt_dash_zh"),
            ],
            window,
            cx,
        );
        refresh_select(
            &self.download.mod_list_style_select,
            &[
                t!("settings.dl_mod_style_zh_title"),
                t!("settings.dl_mod_style_en_title"),
                t!("settings.dl_mod_style_file_only"),
            ],
            window,
            cx,
        );
    }

    /// 刷新语言同步、Java 与启动参数相关下拉框的本地化选项文案。
    fn sync_runtime_locale_selects(&self, window: &mut Window, cx: &mut Context<Self>) {
        refresh_select(
            &self.language.game_language_sync_select,
            &[
                t!("settings.lang_game_sync_first_only"),
                t!("settings.lang_game_sync_always"),
                t!("settings.lang_game_sync_off"),
            ],
            window,
            cx,
        );
        refresh_select(
            &self.java.java_mode_select,
            &[
                t!("settings.java_mode_auto"),
                t!("settings.java_mode_manual"),
            ],
            window,
            cx,
        );
        refresh_select(
            &self.java.java_source_select,
            &[
                t!("settings.java_source_auto"),
                t!("settings.java_source_mojang"),
                t!("settings.java_source_adoptium"),
                t!("settings.java_source_zulu"),
            ],
            window,
            cx,
        );
        refresh_select(
            &self.launch.window_size_select,
            &[
                t!("settings.win_size_default").to_string(),
                t!("settings.win_size_fullscreen").to_string(),
                "1280×720".to_owned(),
                "1920×1080".to_owned(),
                t!("settings.win_size_custom").to_string(),
            ],
            window,
            cx,
        );
        refresh_select(
            &self.launch.launcher_visibility_select,
            &[
                t!("settings.vis_keep_open"),
                t!("settings.vis_minimize_tray"),
                t!("settings.vis_close_on_launch"),
            ],
            window,
            cx,
        );
    }

    /// 刷新主题强调色与窗口材质下拉框的本地化选项文案。
    fn sync_theme_locale_selects(&self, window: &mut Window, cx: &mut Context<Self>) {
        let accent_items: Vec<_> = AccentId::all().iter().map(|a| t!(a.i18n_key())).collect();
        refresh_select(&self.theme.accent_select, &accent_items, window, cx);
        let backdrop_items: Vec<_> = WindowBackdropMode::all()
            .iter()
            .map(|b| t!(b.i18n_key()))
            .collect();
        refresh_select(&self.theme.backdrop_select, &backdrop_items, window, cx);
    }
}

fn refresh_select(
    select: &StringSelect,
    items: &[impl AsRef<str>],
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) {
    let list: Vec<SharedString> = items
        .iter()
        .map(|s| SharedString::from(s.as_ref().to_owned()))
        .collect();
    select.update(cx, |s, cx| {
        let selected = s.selected_index(cx);
        s.set_items(SearchableVec::new(list), window, cx);
        if let Some(idx) = selected {
            s.set_selected_index(Some(idx), window, cx);
        }
    });
}
