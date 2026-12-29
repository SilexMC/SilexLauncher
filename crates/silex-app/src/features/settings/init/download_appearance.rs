//! 全局设置页下载与外观控件初始化及订阅绑定。

use gpui_kit::component::input::InputState;
use gpui_kit::component::select::SelectEvent;
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{AppContext, Context, Entity, Subscription, Window};
use rust_i18n::t;
use silex_core::config::{
    AppConfig, CommunityFileNameFormat, MirrorPolicy, ModListStyle, SourceMirrorMode,
};

use crate::app::AppState;
use crate::features::settings::SettingsPage;
use crate::features::settings::init::{StringSelect, new_select, new_slider, slider_value};
use crate::features::settings::store::{
    set_community_file_name_format, set_community_mirror, set_mirror_policy, set_mod_list_style,
    set_version_list_mirror, validate_mirror_base_url,
};
use crate::ui::theme::{AccentId, SilexTheme, WindowBackdropMode};

pub(super) struct DownloadControls {
    pub(super) mirror_url_input: Entity<InputState>,
    pub(super) mirror_fallback_official: bool,
    pub(super) file_source_select: StringSelect,
    pub(super) version_list_source_select: StringSelect,
    pub(super) community_source_select: StringSelect,
    pub(super) community_format_select: StringSelect,
    pub(super) mod_list_style_select: StringSelect,
}

/// 初始化下载相关选择框、自定义镜像输入框及全部变更订阅。
pub(super) fn init_download_controls(
    config: &AppConfig,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> (DownloadControls, Vec<Subscription>) {
    let (initial_url, initial_fallback, initial_idx) = match &config.mirror {
        MirrorPolicy::Auto => (String::new(), true, 0),
        MirrorPolicy::BmclapiOnly => (String::new(), true, 1),
        MirrorPolicy::OfficialOnly => (String::new(), true, 2),
        MirrorPolicy::Custom {
            base_url,
            fallback_official,
        } => (base_url.clone(), *fallback_official, 3),
    };

    let version_list_idx = source_mode_to_index(config.version_list_mirror);
    let community_src_idx = source_mode_to_index(config.community_mirror);
    let community_fmt_idx = match config.community_file_name_format {
        CommunityFileNameFormat::BracketTitle => 0,
        CommunityFileNameFormat::Original => 1,
        CommunityFileNameFormat::DashTitle => 2,
    };
    let mod_style_idx = match config.mod_list_style {
        ModListStyle::TitleAndFile => 0,
        ModListStyle::FileAndTitle => 1,
        ModListStyle::FileOnly => 2,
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
    let version_list_source_select = new_select(
        &[
            t!("settings.dl_src_official_fallback"),
            t!("settings.dl_src_bmclapi_first"),
            t!("settings.dl_src_official_only"),
        ],
        version_list_idx,
        window,
        cx,
    );
    let community_source_select = new_select(
        &[
            t!("settings.dl_community_src_fallback"),
            t!("settings.dl_community_src_mirror"),
            t!("settings.dl_community_src_official"),
        ],
        community_src_idx,
        window,
        cx,
    );
    let community_format_select = new_select(
        &[
            t!("settings.dl_fmt_bracket_zh"),
            t!("settings.dl_fmt_original"),
            t!("settings.dl_fmt_dash_zh"),
        ],
        community_fmt_idx,
        window,
        cx,
    );
    let mod_list_style_select = new_select(
        &[
            t!("settings.dl_mod_style_zh_title"),
            t!("settings.dl_mod_style_en_title"),
            t!("settings.dl_mod_style_file_only"),
        ],
        mod_style_idx,
        window,
        cx,
    );

    let file_src_sub = subscribe_file_source(&file_source_select, cx);
    let version_list_sub = cx.subscribe(
        &version_list_source_select,
        |_, entity, event: &SelectEvent<_>, cx| {
            if matches!(event, SelectEvent::Confirm(_)) {
                let row = entity.read(cx).selected_index(cx).map(|ix| ix.row);
                set_version_list_mirror(cx, index_to_source_mode(row));
                cx.notify();
            }
        },
    );
    let community_src_sub = cx.subscribe(
        &community_source_select,
        |_, entity, event: &SelectEvent<_>, cx| {
            if matches!(event, SelectEvent::Confirm(_)) {
                let row = entity.read(cx).selected_index(cx).map(|ix| ix.row);
                set_community_mirror(cx, index_to_source_mode(row));
                cx.notify();
            }
        },
    );
    let community_fmt_sub = cx.subscribe(
        &community_format_select,
        |_, entity, event: &SelectEvent<_>, cx| {
            if matches!(event, SelectEvent::Confirm(_)) {
                let fmt = match entity.read(cx).selected_index(cx).map(|ix| ix.row) {
                    Some(0) => CommunityFileNameFormat::BracketTitle,
                    Some(2) => CommunityFileNameFormat::DashTitle,
                    _ => CommunityFileNameFormat::Original,
                };
                set_community_file_name_format(cx, fmt);
                cx.notify();
            }
        },
    );
    let mod_style_sub = cx.subscribe(
        &mod_list_style_select,
        |_, entity, event: &SelectEvent<_>, cx| {
            if matches!(event, SelectEvent::Confirm(_)) {
                let style = match entity.read(cx).selected_index(cx).map(|ix| ix.row) {
                    Some(1) => ModListStyle::FileAndTitle,
                    Some(2) => ModListStyle::FileOnly,
                    _ => ModListStyle::TitleAndFile,
                };
                set_mod_list_style(cx, style);
                cx.notify();
            }
        },
    );

    let controls = DownloadControls {
        mirror_url_input,
        mirror_fallback_official: initial_fallback,
        file_source_select,
        version_list_source_select,
        community_source_select,
        community_format_select,
        mod_list_style_select,
    };
    (
        controls,
        vec![
            file_src_sub,
            version_list_sub,
            community_src_sub,
            community_fmt_sub,
            mod_style_sub,
        ],
    )
}

const fn source_mode_to_index(mode: SourceMirrorMode) -> usize {
    match mode {
        SourceMirrorMode::Auto => 0,
        SourceMirrorMode::MirrorOnly => 1,
        SourceMirrorMode::OfficialOnly => 2,
    }
}

const fn index_to_source_mode(row: Option<usize>) -> SourceMirrorMode {
    match row {
        Some(1) => SourceMirrorMode::MirrorOnly,
        Some(2) => SourceMirrorMode::OfficialOnly,
        _ => SourceMirrorMode::Auto,
    }
}

/// 订阅下载源切换事件并持久化镜像策略。
pub(super) fn subscribe_file_source(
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
                        let raw = this.download.mirror_url_input.read(cx).value().to_string();
                        let base_url = validate_mirror_base_url(&raw)
                            .unwrap_or_else(|_| "https://bmclapi2.bangbang93.com".to_owned());
                        MirrorPolicy::Custom {
                            base_url,
                            fallback_official: this.download.mirror_fallback_official,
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
pub(super) fn init_appearance_controls(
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
            let opacity = slider_value(event);
            if matches!(event, SliderEvent::Release(_)) {
                AppState::set_backdrop(cx, backdrop, opacity);
            } else {
                AppState::set_backdrop_preview(cx, backdrop, opacity);
            }
        });

    (
        accent_select,
        backdrop_select,
        backdrop_opacity_slider,
        vec![accent_sub, backdrop_sub, backdrop_opacity_sub],
    )
}
