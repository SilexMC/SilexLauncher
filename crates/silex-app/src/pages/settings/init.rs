//! 全局设置页控件初始化与状态订阅绑定。

use gpui_kit::component::IndexPath;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{AppContext, Context, Entity, SharedString, Subscription, Window};
use rust_i18n::t;
use silex_core::config::{GlobalLaunchConfig, LauncherVisibility, MirrorPolicy, WindowSizePreset};

use crate::i18n::AppLocale;
use crate::pages::settings::{SettingsPage, SettingsSection};
use crate::state::AppState;
use crate::state::instances::resources::maintenance as res_maintenance;
use crate::state::settings::{
    set_mirror_policy, update_and_persist_config, validate_mirror_base_url,
};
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
    window_size_select: StringSelect,
    window_size_custom: bool,
    window_width_input: Entity<InputState>,
    window_height_input: Entity<InputState>,
    launcher_visibility_select: StringSelect,
    custom_info_input: Entity<InputState>,
    jvm_args_input: Entity<InputState>,
    game_args_input: Entity<InputState>,
    pre_launch_cmd_input: Entity<InputState>,
}

/// 初始化语言、Java 探测模式、启动选项及高级启动参数控件与订阅。
fn init_runtime_controls(
    locale: AppLocale,
    launch: &GlobalLaunchConfig,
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
    let sys_memory = silex_core::platform::memory::probe_system_memory();
    let slider_max_gb = sys_memory
        .as_ref()
        .map(|m| ((m.total_mb as f32 / 1024.0) - 1.0).floor().clamp(4.0, 64.0))
        .unwrap_or(12.0);
    let xms_slider_max_gb = slider_max_gb.min(16.0).max(2.0);
    let xmx_gb = (launch.memory_max_mb as f32 / 1024.0).clamp(1.0, slider_max_gb);
    let xms_gb = (launch.memory_min_mb as f32 / 1024.0).clamp(0.25, xms_slider_max_gb);
    let xmx_slider = new_slider(1.0, slider_max_gb, xmx_gb, cx);
    let xms_slider = new_slider(0.25, xms_slider_max_gb, xms_gb, cx);

    let (win_idx, win_custom, init_w, init_h) = match launch.window_size {
        WindowSizePreset::Default => (0, false, 854, 480),
        WindowSizePreset::Fullscreen => (1, false, 854, 480),
        WindowSizePreset::Custom { width: 1280, height: 720 } => (2, false, 1280, 720),
        WindowSizePreset::Custom { width: 1920, height: 1080 } => (3, false, 1920, 1080),
        WindowSizePreset::Custom { width, height } => (4, true, width, height),
    };
    let window_size_select = new_select(
        &["默认 (854×480)", "全屏", "1280×720", "1920×1080", "自定义"],
        win_idx,
        window,
        cx,
    );
    let window_width_input = cx.new(|cx| {
        let mut s = InputState::new(window, cx).placeholder("854");
        s.set_value(init_w.to_string(), window, cx);
        s
    });
    let window_height_input = cx.new(|cx| {
        let mut s = InputState::new(window, cx).placeholder("480");
        s.set_value(init_h.to_string(), window, cx);
        s
    });

    let vis_idx = match launch.launcher_visibility {
        LauncherVisibility::KeepOpen => 0,
        LauncherVisibility::MinimizeToTray => 1,
        LauncherVisibility::CloseOnLaunch => 2,
    };
    let launcher_visibility_select = new_select(
        &[
            "游戏启动后保持不变",
            "游戏启动后收纳到托盘",
            "游戏启动后关闭启动器",
        ],
        vis_idx,
        window,
        cx,
    );

    let custom_info_val = launch.custom_info.clone();
    let custom_info_input = cx.new(|cx| {
        let mut s = InputState::new(window, cx).placeholder("SilexLauncher");
        s.set_value(custom_info_val, window, cx);
        s
    });
    let jvm_args_val = launch.jvm_args.clone();
    let jvm_args_input = cx.new(|cx| {
        let mut s = InputState::new(window, cx).placeholder("-XX:+UseG1GC ...");
        s.set_value(jvm_args_val, window, cx);
        s
    });
    let game_args_val = launch.game_args.clone();
    let game_args_input = cx.new(|cx| {
        let mut s = InputState::new(window, cx).placeholder("例如 --demo（空格分隔）");
        s.set_value(game_args_val, window, cx);
        s
    });
    let pre_cmd_val = launch.pre_launch_command.clone();
    let pre_launch_cmd_input = cx.new(|cx| {
        let mut s = InputState::new(window, cx).placeholder("游戏启动前在实例目录执行的命令");
        s.set_value(pre_cmd_val, window, cx);
        s
    });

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
        let min_mb = this.memory_min_mb;
        if matches!(event, SliderEvent::Release(_)) {
            update_and_persist_config(
                cx,
                move |cfg| {
                    cfg.launch.memory_max_mb = mb;
                    cfg.launch.memory_min_mb = min_mb;
                },
                None,
            );
        }
        cx.notify();
    });
    let xms_sub = cx.subscribe(&xms_slider, |this, _, event: &SliderEvent, cx| {
        let mb = (slider_value(event) * 1024.0).round().max(256.0) as u32;
        this.memory_min_mb = mb.min(this.memory_max_mb);
        let min_mb = this.memory_min_mb;
        if matches!(event, SliderEvent::Release(_)) {
            update_and_persist_config(
                cx,
                move |cfg| {
                    cfg.launch.memory_min_mb = min_mb;
                },
                None,
            );
        }
        cx.notify();
    });
    let win_size_sub = cx.subscribe(
        &window_size_select,
        |this, entity, event: &SelectEvent<_>, cx| {
            if matches!(event, SelectEvent::Confirm(_)) {
                let row = entity.read(cx).selected_index(cx).map(|ix| ix.row);
                this.window_size_custom = row == Some(4);
                let preset = match row {
                    Some(1) => WindowSizePreset::Fullscreen,
                    Some(2) => WindowSizePreset::Custom {
                        width: 1280,
                        height: 720,
                    },
                    Some(3) => WindowSizePreset::Custom {
                        width: 1920,
                        height: 1080,
                    },
                    Some(4) => {
                        let w = this
                            .window_width_input
                            .read(cx)
                            .value()
                            .trim()
                            .parse::<u32>()
                            .unwrap_or(854)
                            .max(320);
                        let h = this
                            .window_height_input
                            .read(cx)
                            .value()
                            .trim()
                            .parse::<u32>()
                            .unwrap_or(480)
                            .max(240);
                        WindowSizePreset::Custom {
                            width: w,
                            height: h,
                        }
                    }
                    _ => WindowSizePreset::Default,
                };
                update_and_persist_config(cx, move |cfg| cfg.launch.window_size = preset, None);
                cx.notify();
            }
        },
    );
    let win_w_sub = cx.subscribe(&window_width_input, |this, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. })
            && this.window_size_custom
        {
            let w = this
                .window_width_input
                .read(cx)
                .value()
                .trim()
                .parse::<u32>()
                .unwrap_or(854)
                .max(320);
            let h = this
                .window_height_input
                .read(cx)
                .value()
                .trim()
                .parse::<u32>()
                .unwrap_or(480)
                .max(240);
            update_and_persist_config(
                cx,
                move |cfg| {
                    cfg.launch.window_size = WindowSizePreset::Custom {
                        width: w,
                        height: h,
                    }
                },
                None,
            );
        }
    });
    let win_h_sub = cx.subscribe(&window_height_input, |this, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. })
            && this.window_size_custom
        {
            let w = this
                .window_width_input
                .read(cx)
                .value()
                .trim()
                .parse::<u32>()
                .unwrap_or(854)
                .max(320);
            let h = this
                .window_height_input
                .read(cx)
                .value()
                .trim()
                .parse::<u32>()
                .unwrap_or(480)
                .max(240);
            update_and_persist_config(
                cx,
                move |cfg| {
                    cfg.launch.window_size = WindowSizePreset::Custom {
                        width: w,
                        height: h,
                    }
                },
                None,
            );
        }
    });
    let vis_sub = cx.subscribe(
        &launcher_visibility_select,
        |_, entity, event: &SelectEvent<_>, cx| {
            if matches!(event, SelectEvent::Confirm(_)) {
                let row = entity.read(cx).selected_index(cx).map(|ix| ix.row);
                let vis = match row {
                    Some(1) => LauncherVisibility::MinimizeToTray,
                    Some(2) => LauncherVisibility::CloseOnLaunch,
                    _ => LauncherVisibility::KeepOpen,
                };
                update_and_persist_config(
                    cx,
                    move |cfg| cfg.launch.launcher_visibility = vis,
                    None,
                );
                cx.notify();
            }
        },
    );
    let custom_info_sub = cx.subscribe(&custom_info_input, |_, input, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
            let val = input.read(cx).value().trim().to_owned();
            update_and_persist_config(cx, move |cfg| cfg.launch.custom_info = val, None);
        }
    });
    let jvm_sub = cx.subscribe(&jvm_args_input, |_, input, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
            let val = input.read(cx).value().trim().to_owned();
            update_and_persist_config(cx, move |cfg| cfg.launch.jvm_args = val, None);
        }
    });
    let game_args_sub = cx.subscribe(&game_args_input, |_, input, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
            let val = input.read(cx).value().trim().to_owned();
            update_and_persist_config(cx, move |cfg| cfg.launch.game_args = val, None);
        }
    });
    let pre_cmd_sub = cx.subscribe(&pre_launch_cmd_input, |_, input, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
            let val = input.read(cx).value().trim().to_owned();
            update_and_persist_config(cx, move |cfg| cfg.launch.pre_launch_command = val, None);
        }
    });

    (
        RuntimeControls {
            language_select,
            java_mode_select,
            xmx_slider,
            xms_slider,
            window_size_select,
            window_size_custom: win_custom,
            window_width_input,
            window_height_input,
            launcher_visibility_select,
            custom_info_input,
            jvm_args_input,
            game_args_input,
            pre_launch_cmd_input,
        },
        vec![
            lang_sub,
            java_mode_sub,
            xmx_sub,
            xms_sub,
            win_size_sub,
            win_w_sub,
            win_h_sub,
            vis_sub,
            custom_info_sub,
            jvm_sub,
            game_args_sub,
            pre_cmd_sub,
        ],
    )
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

        let (dl, file_src_sub) = init_download_controls(&mirror, window, cx);
        let (accent_select, backdrop_select, backdrop_opacity_slider, appearance_subs) =
            init_appearance_controls(window, cx);
        let (rt, runtime_subs) = init_runtime_controls(locale, &launch, window, cx);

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
