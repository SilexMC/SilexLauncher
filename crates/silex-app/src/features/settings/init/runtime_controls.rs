//! 全局设置页语言、Java 探测、启动选项及高级启动参数控件与订阅初始化。

use gpui_kit::component::select::SelectEvent;
use gpui_kit::{Context, Subscription, Window};
use rust_i18n::t;
use silex_core::config::{
    GameLanguageSyncMode, GlobalLaunchConfig, JavaSettingsConfig, LauncherVisibility,
};
use silex_core::java::JavaRuntimeSource;

use crate::app::AppState;
use crate::features::settings::SettingsPage;
use crate::features::settings::init::new_select;
use crate::features::settings::init::runtime_form::{
    RuntimeControls, init_memory_sliders, init_window_controls, new_text_input,
    subscribe_launch_text_input,
};
use crate::features::settings::store::{
    set_java_auto_select, set_java_download_source, update_and_persist_config,
};
use crate::infra::i18n::AppLocale;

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
                this.java.java_auto = auto;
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
                this.java.java_download_source = source;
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
