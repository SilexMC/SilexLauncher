//! 全局设置页控件初始化与状态订阅绑定。

use gpui_kit::component::IndexPath;
use gpui_kit::component::input::InputState;
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{AppContext, Context, Entity, SharedString, Subscription, Window};
use rust_i18n::t;
use silex_core::config::MirrorPolicy;

use crate::i18n::AppLocale;
use crate::pages::settings::{SettingsPage, SettingsSection};
use crate::state::AppState;
use crate::state::instances::resources::maintenance as res_maintenance;
use crate::state::settings::{set_mirror_policy, validate_mirror_base_url};
use crate::theme::{AccentId, SilexTheme, WindowBackdropMode};

type StringSelect = Entity<SelectState<SearchableVec<SharedString>>>;

fn new_select(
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

fn new_slider(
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

fn slider_value(event: &SliderEvent) -> f32 {
    match event {
        SliderEvent::Change(v) | SliderEvent::Release(v) => v.start(),
    }
}

struct DownloadControls {
    mirror_url_input: Entity<InputState>,
    mirror_fallback_official: bool,
    file_source_select: StringSelect,
    version_list_source_select: StringSelect,
    community_source_select: StringSelect,
    community_format_select: StringSelect,
    mod_list_style_select: StringSelect,
    quick_download_select: StringSelect,
}

/// 初始化下载相关选择框、自定义镜像输入框及镜像源变更订阅。
fn init_download_controls(
    mirror: &MirrorPolicy,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> (DownloadControls, Subscription) {
    let (initial_url, initial_fallback, initial_idx) = match mirror {
        MirrorPolicy::Auto => (String::new(), true, 0),
        MirrorPolicy::BmclapiOnly => (String::new(), true, 1),
        MirrorPolicy::OfficialOnly => (String::new(), true, 2),
        MirrorPolicy::Custom {
            base_url,
            fallback_official,
        } => (base_url.clone(), *fallback_official, 3),
    };

    let mirror_url_input = cx.new(|cx| {
        let mut state = InputState::new(window, cx)
            .placeholder(t!("settings.mirror_custom_placeholder").to_string());
        if !initial_url.is_empty() {
            state.set_value(initial_url, window, cx);
        }
        state
    });

    let file_source_select = new_select(
        &[
            t!("settings.dl_src_official_fallback"),
            t!("settings.dl_src_bmclapi_first"),
            t!("settings.dl_src_official_only"),
            t!("settings.dl_src_custom"),
        ],
        initial_idx,
        window,
        cx,
    );
    let file_src_sub = subscribe_file_source(&file_source_select, cx);

    let controls = DownloadControls {
        mirror_url_input,
        mirror_fallback_official: initial_fallback,
        file_source_select,
        version_list_source_select: new_select(
            &[
                t!("settings.dl_src_official_fallback"),
                t!("settings.dl_src_bmclapi_first"),
                t!("settings.dl_src_official_only"),
            ],
            0,
            window,
            cx,
        ),
        community_source_select: new_select(
            &[
                t!("settings.dl_community_src_fallback"),
                t!("settings.dl_community_src_mirror"),
                t!("settings.dl_community_src_official"),
            ],
            0,
            window,
            cx,
        ),
        community_format_select: new_select(
            &[
                t!("settings.dl_fmt_bracket_zh"),
                t!("settings.dl_fmt_original"),
                t!("settings.dl_fmt_dash_zh"),
            ],
            0,
            window,
            cx,
        ),
        mod_list_style_select: new_select(
            &[
                t!("settings.dl_mod_style_zh_title"),
                t!("settings.dl_mod_style_en_title"),
                t!("settings.dl_mod_style_file_only"),
            ],
            0,
            window,
            cx,
        ),
        quick_download_select: new_select(
            &[
                t!("settings.dl_quick_ask"),
                t!("settings.dl_quick_current"),
                t!("settings.dl_quick_save_only"),
            ],
            0,
            window,
            cx,
        ),
    };
    (controls, file_src_sub)
}

/// 订阅下载源切换事件并持久化镜像策略。
fn subscribe_file_source(
    file_source_select: &StringSelect,
    cx: &mut Context<SettingsPage>,
) -> Subscription {
    cx.subscribe(
        file_source_select,
        |this, entity, event: &SelectEvent<_>, cx| {
            if matches!(event, SelectEvent::Confirm(_)) {
                let row = entity.read(cx).selected_index(cx).map(|ix| ix.row);
                let policy = match row {
                    Some(1) => MirrorPolicy::BmclapiOnly,
                    Some(2) => MirrorPolicy::OfficialOnly,
                    Some(3) => {
                        let raw = this.mirror_url_input.read(cx).value().to_string();
                        let base_url = validate_mirror_base_url(&raw)
                            .unwrap_or_else(|_| "https://bmclapi2.bangbang93.com".to_owned());
                        MirrorPolicy::Custom {
                            base_url,
                            fallback_official: this.mirror_fallback_official,
                        }
                    }
                    _ => MirrorPolicy::Auto,
                };
                set_mirror_policy(cx, policy);
                cx.notify();
            }
        },
    )
}

/// 初始化主题强调色、窗口背景材质及透明度滑块控件与订阅。
fn init_appearance_controls(
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> (
    StringSelect,
    StringSelect,
    Entity<SliderState>,
    Vec<Subscription>,
) {
    let cur_theme = SilexTheme::current(cx);
    let accent_idx = AccentId::all()
        .iter()
        .position(|a| *a == cur_theme.accent)
        .unwrap_or(0);
    let backdrop_idx = WindowBackdropMode::all()
        .iter()
        .position(|b| *b == cur_theme.backdrop)
        .unwrap_or(0);

    let accent_items: Vec<_> = AccentId::all().iter().map(|a| t!(a.i18n_key())).collect();
    let backdrop_items: Vec<_> = WindowBackdropMode::all()
        .iter()
        .map(|b| t!(b.i18n_key()))
        .collect();
    let accent_select = new_select(&accent_items, accent_idx, window, cx);
    let backdrop_select = new_select(&backdrop_items, backdrop_idx, window, cx);
    let backdrop_opacity_slider = new_slider(0.20, 0.95, cur_theme.backdrop_opacity, cx);

    let accent_sub = cx.subscribe(&accent_select, |_, entity, event: &SelectEvent<_>, cx| {
        if matches!(event, SelectEvent::Confirm(_))
            && let Some(row) = entity.read(cx).selected_index(cx).map(|ix| ix.row)
            && let Some(acc) = AccentId::all().get(row).copied()
        {
            let mode = SilexTheme::current(cx).mode;
            AppState::set_theme(cx, mode, acc);
        }
    });
    let backdrop_sub = cx.subscribe(&backdrop_select, |_, entity, event: &SelectEvent<_>, cx| {
        if matches!(event, SelectEvent::Confirm(_))
            && let Some(row) = entity.read(cx).selected_index(cx).map(|ix| ix.row)
            && let Some(mode) = WindowBackdropMode::all().get(row).copied()
        {
            let opacity = SilexTheme::current(cx).backdrop_opacity;
            AppState::set_backdrop(cx, mode, opacity);
        }
    });
    let backdrop_opacity_sub =
        cx.subscribe(&backdrop_opacity_slider, |_, _, event: &SliderEvent, cx| {
            let backdrop = SilexTheme::current(cx).backdrop;
            AppState::set_backdrop(cx, backdrop, slider_value(event));
        });

    (
        accent_select,
        backdrop_select,
        backdrop_opacity_slider,
        vec![accent_sub, backdrop_sub, backdrop_opacity_sub],
    )
}

struct RuntimeControls {
    language_select: StringSelect,
    java_mode_select: StringSelect,
    xmx_slider: Entity<SliderState>,
    xms_slider: Entity<SliderState>,
}

/// 初始化语言、Java 探测模式及内存滑块控件与订阅。
fn init_runtime_controls(
    locale: AppLocale,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> (RuntimeControls, Vec<Subscription>) {
    let lang_idx = if locale == AppLocale::EnUs { 1 } else { 0 };
    let language_select = new_select(&["简体中文", "English"], lang_idx, window, cx);
    let java_mode_select = new_select(
        &[
            t!("settings.java_mode_auto"),
            t!("settings.java_mode_manual"),
        ],
        0,
        window,
        cx,
    );
    let xmx_slider = new_slider(1.0, 12.0, 4.0, cx);
    let xms_slider = new_slider(0.25, 8.0, 0.5, cx);

    let lang_sub = cx.subscribe(&language_select, |_, entity, event: &SelectEvent<_>, cx| {
        if matches!(event, SelectEvent::Confirm(_)) {
            let row = entity.read(cx).selected_index(cx).map(|ix| ix.row);
            let next = if row == Some(1) {
                AppLocale::EnUs
            } else {
                AppLocale::ZhCn
            };
            AppState::set_locale(cx, next);
        }
    });
    let java_mode_sub = cx.subscribe(
        &java_mode_select,
        |this, entity, event: &SelectEvent<_>, cx| {
            if matches!(event, SelectEvent::Confirm(_)) {
                this.java_auto = entity.read(cx).selected_index(cx).map(|ix| ix.row) != Some(1);
                cx.notify();
            }
        },
    );
    let xmx_sub = cx.subscribe(&xmx_slider, |this, _, event: &SliderEvent, cx| {
        let mb = (slider_value(event) * 1024.0).round().max(1024.0) as u32;
        this.memory_max_mb = mb;
        if this.memory_min_mb > mb {
            this.memory_min_mb = mb;
        }
        cx.notify();
    });
    let xms_sub = cx.subscribe(&xms_slider, |this, _, event: &SliderEvent, cx| {
        let mb = (slider_value(event) * 1024.0).round().max(256.0) as u32;
        this.memory_min_mb = mb.min(this.memory_max_mb);
        cx.notify();
    });

    (
        RuntimeControls {
            language_select,
            java_mode_select,
            xmx_slider,
            xms_slider,
        },
        vec![lang_sub, java_mode_sub, xmx_sub, xms_sub],
    )
}

impl SettingsPage {
    /// 构造全局设置页实体并从当前全局状态初始化各控件。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (mirror, locale, versions, resources) = {
            let app = cx.global::<AppState>();
            (
                app.config.mirror.clone(),
                app.locale,
                app.instances.clone(),
                app.resources.clone(),
            )
        };

        let (dl, file_src_sub) = init_download_controls(&mirror, window, cx);
        let (accent_select, backdrop_select, backdrop_opacity_slider, appearance_subs) =
            init_appearance_controls(window, cx);
        let (rt, runtime_subs) = init_runtime_controls(locale, window, cx);

        let ver_sub = cx.observe(&versions, |_, _, cx| cx.notify());
        let res_sub = cx.observe(&resources, |_, _, cx| cx.notify());
        res_maintenance::refresh_library_stats(cx);

        let mut subscriptions = vec![ver_sub, res_sub, file_src_sub];
        subscriptions.extend(appearance_subs);
        subscriptions.extend(runtime_subs);

        Self {
            section: SettingsSection::General,
            diagnostic_log: false,
            mirror_url_input: dl.mirror_url_input,
            mirror_fallback_official: dl.mirror_fallback_official,
            file_source_select: dl.file_source_select,
            version_list_source_select: dl.version_list_source_select,
            auto_select_new_instance: true,
            community_source_select: dl.community_source_select,
            community_format_select: dl.community_format_select,
            mod_list_style_select: dl.mod_list_style_select,
            quick_download_select: dl.quick_download_select,
            hide_quilt_loader: true,
            auto_install_mod_deps: true,
            language_select: rt.language_select,
            auto_game_language: true,
            memory_auto: true,
            memory_max_mb: 4096,
            memory_min_mb: 512,
            xmx_slider: rt.xmx_slider,
            xms_slider: rt.xms_slider,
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
