//! 全局设置页语言、Java 探测、内存滑块、窗口及高级启动参数控件初始化。

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::SelectEvent;
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{AppContext, Context, Entity, Subscription, Window};
use rust_i18n::t;
use silex_core::config::{
    GameLanguageSyncMode, GlobalLaunchConfig, JavaSettingsConfig, LauncherVisibility,
    WindowSizePreset,
};
use silex_core::java::JavaRuntimeSource;

use crate::infra::i18n::AppLocale;
use crate::pages::settings::SettingsPage;
use crate::pages::settings::init::{StringSelect, new_select, new_slider, slider_value};
use crate::state::AppState;
use crate::state::settings::{
    set_java_auto_select, set_java_download_source, update_and_persist_config,
};

pub(super) struct RuntimeControls {
    pub(super) language_select: StringSelect,
    pub(super) game_language_sync_select: StringSelect,
    pub(super) java_mode_select: StringSelect,
    pub(super) java_source_select: StringSelect,
    pub(super) xmx_slider: Entity<SliderState>,
    pub(super) xms_slider: Entity<SliderState>,
    pub(super) window_size_select: StringSelect,
    pub(super) window_size_custom: bool,
    pub(super) window_width_input: Entity<InputState>,
    pub(super) window_height_input: Entity<InputState>,
    pub(super) launcher_visibility_select: StringSelect,
    pub(super) custom_info_input: Entity<InputState>,
    pub(super) jvm_args_input: Entity<InputState>,
    pub(super) game_args_input: Entity<InputState>,
    pub(super) pre_launch_cmd_input: Entity<InputState>,
}

fn new_text_input(
    placeholder: impl Into<gpui_kit::SharedString>,
    initial: String,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> Entity<InputState> {
    cx.new(|cx| {
        let mut s = InputState::new(window, cx).placeholder(placeholder.into());
        s.set_value(initial, window, cx);
        s
    })
}

/// 解析自定义窗口宽高输入框并持久化到全局启动配置。
fn persist_custom_window_size(page: &SettingsPage, cx: &mut Context<SettingsPage>) {
    let w = page
        .window_width_input
        .read(cx)
        .value()
        .trim()
        .parse::<u32>()
        .unwrap_or(854)
        .max(320);
    let h = page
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

/// 订阅失焦或回车提交的启动参数文本输入框。
fn subscribe_launch_text_input(
    input: &Entity<InputState>,
    setter: fn(&mut GlobalLaunchConfig, String),
    cx: &mut Context<SettingsPage>,
) -> Subscription {
    cx.subscribe(input, move |_, input, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
            let val = input.read(cx).value().trim().to_owned();
            update_and_persist_config(cx, move |cfg| setter(&mut cfg.launch, val), None);
        }
    })
}

fn init_memory_sliders(
    launch: &GlobalLaunchConfig,
    cx: &mut Context<SettingsPage>,
) -> (Entity<SliderState>, Entity<SliderState>, Vec<Subscription>) {
    let sys_memory = silex_core::platform::memory::probe_system_memory();
    let slider_max_gb = sys_memory
        .as_ref()
        .map(|m| {
            ((m.total_mb as f32 / 1024.0) - 1.0)
                .floor()
                .clamp(4.0, 64.0)
        })
        .unwrap_or(12.0);
    let xms_slider_max_gb = slider_max_gb.clamp(2.0, 16.0);
    let xmx_gb = (launch.memory_max_mb as f32 / 1024.0).clamp(1.0, slider_max_gb);
    let xms_gb = (launch.memory_min_mb as f32 / 1024.0).clamp(0.25, xms_slider_max_gb);
    let xmx_slider = new_slider(1.0, slider_max_gb, xmx_gb, cx);
    let xms_slider = new_slider(0.25, xms_slider_max_gb, xms_gb, cx);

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

    (xmx_slider, xms_slider, vec![xmx_sub, xms_sub])
}

fn init_window_controls(
    launch: &GlobalLaunchConfig,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> (
    StringSelect,
    bool,
    Entity<InputState>,
    Entity<InputState>,
    Vec<Subscription>,
) {
    let (win_idx, win_custom, init_w, init_h) = match launch.window_size {
        WindowSizePreset::Default => (0, false, 854, 480),
        WindowSizePreset::Fullscreen => (1, false, 854, 480),
        WindowSizePreset::Custom {
            width: 1280,
            height: 720,
        } => (2, false, 1280, 720),
        WindowSizePreset::Custom {
            width: 1920,
            height: 1080,
        } => (3, false, 1920, 1080),
        WindowSizePreset::Custom { width, height } => (4, true, width, height),
    };
    let window_size_select = new_select(
        &[
            t!("settings.win_size_default").to_string(),
            t!("settings.win_size_fullscreen").to_string(),
            "1280×720".to_owned(),
            "1920×1080".to_owned(),
            t!("settings.win_size_custom").to_string(),
        ],
        win_idx,
        window,
        cx,
    );
    let window_width_input = new_text_input("854", init_w.to_string(), window, cx);
    let window_height_input = new_text_input("480", init_h.to_string(), window, cx);

    let win_size_sub = cx.subscribe(
        &window_size_select,
        |this, entity, event: &SelectEvent<_>, cx| {
            if matches!(event, SelectEvent::Confirm(_)) {
                let row = entity.read(cx).selected_index(cx).map(|ix| ix.row);
                this.window_size_custom = row == Some(4);
                match row {
                    Some(1) => update_and_persist_config(
                        cx,
                        |cfg| cfg.launch.window_size = WindowSizePreset::Fullscreen,
                        None,
                    ),
                    Some(2) => update_and_persist_config(
                        cx,
                        |cfg| {
                            cfg.launch.window_size = WindowSizePreset::Custom {
                                width: 1280,
                                height: 720,
                            }
                        },
                        None,
                    ),
                    Some(3) => update_and_persist_config(
                        cx,
                        |cfg| {
                            cfg.launch.window_size = WindowSizePreset::Custom {
                                width: 1920,
                                height: 1080,
                            }
                        },
                        None,
                    ),
                    Some(4) => persist_custom_window_size(this, cx),
                    _ => update_and_persist_config(
                        cx,
                        |cfg| cfg.launch.window_size = WindowSizePreset::Default,
                        None,
                    ),
                }
                cx.notify();
            }
        },
    );
    let win_w_sub = cx.subscribe(&window_width_input, |this, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. })
            && this.window_size_custom
        {
            persist_custom_window_size(this, cx);
        }
    });
    let win_h_sub = cx.subscribe(&window_height_input, |this, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. })
            && this.window_size_custom
        {
            persist_custom_window_size(this, cx);
        }
    });

    (
        window_size_select,
        win_custom,
        window_width_input,
        window_height_input,
        vec![win_size_sub, win_w_sub, win_h_sub],
    )
}

/// 初始化语言、Java 探测模式、启动选项及高级启动参数控件与订阅。
pub(super) fn init_runtime_controls(
    locale: AppLocale,
    game_language_sync: GameLanguageSyncMode,
    launch: &GlobalLaunchConfig,
    java: &JavaSettingsConfig,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> (RuntimeControls, Vec<Subscription>) {
    let locales = AppLocale::all();
    let lang_idx = locales.iter().position(|l| *l == locale).unwrap_or(0);
    let lang_labels: Vec<&'static str> = locales.iter().map(|l| l.label()).collect();
    let language_select = new_select(&lang_labels, lang_idx, window, cx);
    let game_lang_sync_idx = match game_language_sync {
        GameLanguageSyncMode::FirstLaunchOnly => 0,
        GameLanguageSyncMode::Always => 1,
        GameLanguageSyncMode::Off => 2,
    };
    let game_language_sync_select = new_select(
        &[
            t!("settings.lang_game_sync_first_only"),
            t!("settings.lang_game_sync_always"),
            t!("settings.lang_game_sync_off"),
        ],
        game_lang_sync_idx,
        window,
        cx,
    );
    let java_mode_idx = if java.auto_select { 0 } else { 1 };
    let java_mode_select = new_select(
        &[
            t!("settings.java_mode_auto"),
            t!("settings.java_mode_manual"),
        ],
        java_mode_idx,
        window,
        cx,
    );
    let java_source_idx = match java.download_source {
        JavaRuntimeSource::Auto => 0,
        JavaRuntimeSource::Mojang => 1,
        JavaRuntimeSource::Adoptium => 2,
        JavaRuntimeSource::AzulZulu => 3,
    };
    let java_source_select = new_select(
        &[
            t!("settings.java_source_auto"),
            t!("settings.java_source_mojang"),
            t!("settings.java_source_adoptium"),
            t!("settings.java_source_zulu"),
        ],
        java_source_idx,
        window,
        cx,
    );
    let (xmx_slider, xms_slider, mem_subs) = init_memory_sliders(launch, cx);
    let (window_size_select, win_custom, window_width_input, window_height_input, win_subs) =
        init_window_controls(launch, window, cx);

    let vis_idx = match launch.launcher_visibility {
        LauncherVisibility::KeepOpen => 0,
        LauncherVisibility::MinimizeToTray => 1,
        LauncherVisibility::CloseOnLaunch => 2,
    };
    let launcher_visibility_select = new_select(
        &[
            t!("settings.vis_keep_open").to_string(),
            t!("settings.vis_minimize_tray").to_string(),
            t!("settings.vis_close_on_launch").to_string(),
        ],
        vis_idx,
        window,
        cx,
    );

    let custom_info_input = new_text_input("SilexLauncher", launch.custom_info.clone(), window, cx);
    let jvm_args_input = new_text_input("-XX:+UseG1GC ...", launch.jvm_args.clone(), window, cx);
    let game_args_input = new_text_input(
        t!("settings.game_args_placeholder").to_string(),
        launch.game_args.clone(),
        window,
        cx,
    );
    let pre_launch_cmd_input = new_text_input(
        t!("settings.pre_launch_cmd_placeholder").to_string(),
        launch.pre_launch_command.clone(),
        window,
        cx,
    );

    let lang_sub = cx.subscribe(&language_select, |_, entity, event: &SelectEvent<_>, cx| {
        if matches!(event, SelectEvent::Confirm(_))
            && let Some(row) = entity.read(cx).selected_index(cx).map(|ix| ix.row)
            && let Some(next) = AppLocale::all().get(row).copied()
        {
            AppState::set_locale(cx, next);
        }
    });
    let game_lang_sync_sub = cx.subscribe(
        &game_language_sync_select,
        |_, entity, event: &SelectEvent<_>, cx| {
            if matches!(event, SelectEvent::Confirm(_)) {
                let mode = match entity.read(cx).selected_index(cx).map(|ix| ix.row) {
                    Some(1) => GameLanguageSyncMode::Always,
                    Some(2) => GameLanguageSyncMode::Off,
                    _ => GameLanguageSyncMode::FirstLaunchOnly,
                };
                update_and_persist_config(cx, move |cfg| cfg.game_language_sync = mode, None);
                cx.notify();
            }
        },
    );
    let java_mode_sub = cx.subscribe(
        &java_mode_select,
        |this, entity, event: &SelectEvent<_>, cx| {
            if matches!(event, SelectEvent::Confirm(_)) {
                let auto = entity.read(cx).selected_index(cx).map(|ix| ix.row) != Some(1);
                this.java_auto = auto;
                set_java_auto_select(cx, auto);
                cx.notify();
            }
        },
    );
    let java_source_sub = cx.subscribe(
        &java_source_select,
        |this, entity, event: &SelectEvent<_>, cx| {
            if matches!(event, SelectEvent::Confirm(_)) {
                let source = match entity.read(cx).selected_index(cx).map(|ix| ix.row) {
                    Some(1) => JavaRuntimeSource::Mojang,
                    Some(2) => JavaRuntimeSource::Adoptium,
                    Some(3) => JavaRuntimeSource::AzulZulu,
                    _ => JavaRuntimeSource::Auto,
                };
                this.java_download_source = source;
                set_java_download_source(cx, source);
                cx.notify();
            }
        },
    );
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
    let custom_info_sub =
        subscribe_launch_text_input(&custom_info_input, |cfg, val| cfg.custom_info = val, cx);
    let jvm_sub = subscribe_launch_text_input(&jvm_args_input, |cfg, val| cfg.jvm_args = val, cx);
    let game_args_sub =
        subscribe_launch_text_input(&game_args_input, |cfg, val| cfg.game_args = val, cx);
    let pre_cmd_sub = subscribe_launch_text_input(
        &pre_launch_cmd_input,
        |cfg, val| cfg.pre_launch_command = val,
        cx,
    );

    let mut subs = vec![
        lang_sub,
        game_lang_sync_sub,
        java_mode_sub,
        java_source_sub,
        vis_sub,
    ];
    subs.extend(mem_subs);
    subs.extend(win_subs);
    subs.extend([custom_info_sub, jvm_sub, game_args_sub, pre_cmd_sub]);

    (
        RuntimeControls {
            language_select,
            game_language_sync_select,
            java_mode_select,
            java_source_select,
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
        subs,
    )
}
