//! 全局设置页（左侧 `192px` 极简窄栏 + 7 项分组设置卡片流）。
//!
//! 严格对照冻结原型 `DesignPrototype/src/pages/settings.ts` 与 `docs/specs/ui-design.md` 实现，
//! 所有配置项修改即时生效并经 `state::settings` 自动原子持久化至 `config.toml`。

mod appearance_about;
mod download;
mod general;
mod performance;
mod runtime_sections;

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::input::InputState;
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectState};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use rust_i18n::t;
use silex_core::config::MirrorPolicy;

use crate::components::motion::keyed_entrance;
use crate::components::{SidebarNav, SidebarNavGroup, SidebarNavItem};
use crate::i18n::AppLocale;
use crate::state::AppState;
use crate::state::settings::{set_mirror_policy, validate_mirror_base_url};
use crate::theme::{AccentId, LayoutTokens, SilexTheme, WindowBackdropMode};

/// 全局设置页左侧 7 项分类导航。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SettingsSection {
    /// 通用（游戏目录、启动器日志）。
    #[default]
    General,
    /// 下载（游戏资源与社区资源获取行为）。
    Download,
    /// 语言（启动器语言与游戏语言）。
    Language,
    /// 性能（全局内存策略与高级启动选项）。
    Performance,
    /// Java（自动探测列表与手动导入验证）。
    Java,
    /// 主题（外观模式与强调色）。
    Theme,
    /// 关于（版本信息、MIT 协议与技术栈致谢）。
    About,
}

/// 持有设置页交互控件状态的视图实体。
pub(crate) struct SettingsPage {
    pub(crate) section: SettingsSection,
    // General
    pub(crate) diagnostic_log: bool,
    // Download
    pub(crate) mirror_url_input: Entity<InputState>,
    pub(crate) mirror_fallback_official: bool,
    pub(crate) file_source_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) version_list_source_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) auto_select_new_instance: bool,
    pub(crate) community_source_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) community_format_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) mod_list_style_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) quick_download_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) hide_quilt_loader: bool,
    pub(crate) auto_install_mod_deps: bool,
    // Language
    pub(crate) language_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) auto_game_language: bool,
    // Performance
    pub(crate) memory_auto: bool,
    pub(crate) memory_max_mb: u32,
    pub(crate) memory_min_mb: u32,
    pub(crate) xmx_slider: Entity<SliderState>,
    pub(crate) xms_slider: Entity<SliderState>,
    pub(crate) advanced_launch_open: bool,
    // Java
    pub(crate) java_auto: bool,
    pub(crate) java_mode_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) selected_java_path: Option<PathBuf>,
    // Theme
    pub(crate) follow_system_theme: bool,
    pub(crate) accent_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) backdrop_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) backdrop_opacity_slider: Entity<SliderState>,
    _subscriptions: Vec<Subscription>,
}

fn new_select(
    items: Vec<SharedString>,
    selected: usize,
    window: &mut Window,
    cx: &mut Context<SettingsPage>,
) -> Entity<SelectState<SearchableVec<SharedString>>> {
    cx.new(|cx| {
        SelectState::new(
            SearchableVec::new(items),
            Some(IndexPath::new(selected)),
            window,
            cx,
        )
    })
}

impl SettingsPage {
    /// 构造全局设置页实体并从当前全局状态初始化各控件。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (initial_mirror_url, initial_fallback, initial_mirror_idx, locale, versions) = {
            let app = cx.global::<AppState>();
            let (m_url, m_fb, m_idx) = match &app.config.mirror {
                MirrorPolicy::Auto => (String::new(), true, 0),
                MirrorPolicy::BmclapiOnly => (String::new(), true, 1),
                MirrorPolicy::OfficialOnly => (String::new(), true, 2),
                MirrorPolicy::Custom {
                    base_url,
                    fallback_official,
                } => (base_url.clone(), *fallback_official, 3),
            };
            (m_url, m_fb, m_idx, app.locale, app.versions.clone())
        };
        let cur_theme = SilexTheme::current(cx);
        let cur_accent = cur_theme.accent;
        let accent_idx = AccentId::all()
            .iter()
            .position(|a| *a == cur_accent)
            .unwrap_or(0);
        let backdrop_idx = WindowBackdropMode::all()
            .iter()
            .position(|b| *b == cur_theme.backdrop)
            .unwrap_or(0);
        let cur_backdrop_opacity = cur_theme.backdrop_opacity;
        let lang_idx = if locale == AppLocale::EnUs { 1 } else { 0 };

        let mirror_url_input = cx.new(|cx| {
            let mut state = InputState::new(window, cx)
                .placeholder(t!("settings.mirror_custom_placeholder").to_string());
            if !initial_mirror_url.is_empty() {
                state.set_value(initial_mirror_url, window, cx);
            }
            state
        });

        let file_source_select = new_select(
            vec![
                t!("settings.dl_src_official_fallback").to_string().into(),
                t!("settings.dl_src_bmclapi_first").to_string().into(),
                t!("settings.dl_src_official_only").to_string().into(),
                t!("settings.dl_src_custom").to_string().into(),
            ],
            initial_mirror_idx,
            window,
            cx,
        );
        let version_list_source_select = new_select(
            vec![
                t!("settings.dl_src_official_fallback").to_string().into(),
                t!("settings.dl_src_bmclapi_first").to_string().into(),
                t!("settings.dl_src_official_only").to_string().into(),
            ],
            0,
            window,
            cx,
        );
        let community_source_select = new_select(
            vec![
                t!("settings.dl_community_src_fallback").to_string().into(),
                t!("settings.dl_community_src_mirror").to_string().into(),
                t!("settings.dl_community_src_official").to_string().into(),
            ],
            0,
            window,
            cx,
        );
        let community_format_select = new_select(
            vec![
                t!("settings.dl_fmt_bracket_zh").to_string().into(),
                t!("settings.dl_fmt_original").to_string().into(),
                t!("settings.dl_fmt_dash_zh").to_string().into(),
            ],
            0,
            window,
            cx,
        );
        let mod_list_style_select = new_select(
            vec![
                t!("settings.dl_mod_style_zh_title").to_string().into(),
                t!("settings.dl_mod_style_en_title").to_string().into(),
                t!("settings.dl_mod_style_file_only").to_string().into(),
            ],
            0,
            window,
            cx,
        );
        let quick_download_select = new_select(
            vec![
                t!("settings.dl_quick_ask").to_string().into(),
                t!("settings.dl_quick_current").to_string().into(),
                t!("settings.dl_quick_save_only").to_string().into(),
            ],
            0,
            window,
            cx,
        );
        let language_select = new_select(
            vec!["简体中文".into(), "English".into()],
            lang_idx,
            window,
            cx,
        );
        let java_mode_select = new_select(
            vec![
                t!("settings.java_mode_auto").to_string().into(),
                t!("settings.java_mode_manual").to_string().into(),
            ],
            0,
            window,
            cx,
        );
        let accent_select = new_select(
            AccentId::all()
                .iter()
                .map(|a| t!(a.i18n_key()).to_string().into())
                .collect(),
            accent_idx,
            window,
            cx,
        );
        let backdrop_select = new_select(
            WindowBackdropMode::all()
                .iter()
                .map(|b| t!(b.i18n_key()).to_string().into())
                .collect(),
            backdrop_idx,
            window,
            cx,
        );
        let backdrop_opacity_slider = cx.new(|_| {
            SliderState::new()
                .min(0.20)
                .max(0.95)
                .step(0.0)
                .default_value(cur_backdrop_opacity)
        });

        let xmx_slider = cx.new(|_| {
            SliderState::new()
                .min(1.0)
                .max(12.0)
                .step(0.0)
                .default_value(4.0)
        });
        let xms_slider = cx.new(|_| {
            SliderState::new()
                .min(0.25)
                .max(8.0)
                .step(0.0)
                .default_value(0.5)
        });

        let file_src_sub = cx.subscribe(
            &file_source_select,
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
        );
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
                    let row = entity.read(cx).selected_index(cx).map(|ix| ix.row);
                    this.java_auto = row != Some(1);
                    cx.notify();
                }
            },
        );
        let accent_sub = cx.subscribe(&accent_select, |_, entity, event: &SelectEvent<_>, cx| {
            if matches!(event, SelectEvent::Confirm(_))
                && let Some(row) = entity.read(cx).selected_index(cx).map(|ix| ix.row)
                && let Some(acc) = AccentId::all().get(row).copied()
            {
                let cur_mode = SilexTheme::current(cx).mode;
                AppState::set_theme(cx, cur_mode, acc);
            }
        });
        let backdrop_sub =
            cx.subscribe(&backdrop_select, |_, entity, event: &SelectEvent<_>, cx| {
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
                let val = match event {
                    SliderEvent::Change(v) | SliderEvent::Release(v) => v.start(),
                };
                let mode = SilexTheme::current(cx).backdrop;
                AppState::set_backdrop(cx, mode, val);
            });
        let xmx_sub = cx.subscribe(&xmx_slider, |this, _, event: &SliderEvent, cx| {
            let val = match event {
                SliderEvent::Change(v) | SliderEvent::Release(v) => v.start(),
            };
            let mb = (val * 1024.0).round().max(1024.0) as u32;
            this.memory_max_mb = mb;
            if this.memory_min_mb > mb {
                this.memory_min_mb = mb;
            }
            cx.notify();
        });
        let xms_sub = cx.subscribe(&xms_slider, |this, _, event: &SliderEvent, cx| {
            let val = match event {
                SliderEvent::Change(v) | SliderEvent::Release(v) => v.start(),
            };
            let mb = (val * 1024.0).round().max(256.0) as u32;
            this.memory_min_mb = mb.min(this.memory_max_mb);
            cx.notify();
        });
        let ver_sub = cx.observe(&versions, |_, _, cx| cx.notify());

        Self {
            section: SettingsSection::General,
            diagnostic_log: false,
            mirror_url_input,
            mirror_fallback_official: initial_fallback,
            file_source_select,
            version_list_source_select,
            auto_select_new_instance: true,
            community_source_select,
            community_format_select,
            mod_list_style_select,
            quick_download_select,
            hide_quilt_loader: true,
            auto_install_mod_deps: true,
            language_select,
            auto_game_language: true,
            memory_auto: true,
            memory_max_mb: 4096,
            memory_min_mb: 512,
            xmx_slider,
            xms_slider,
            advanced_launch_open: false,
            java_auto: true,
            java_mode_select,
            selected_java_path: None,
            follow_system_theme: false,
            accent_select,
            backdrop_select,
            backdrop_opacity_slider,
            _subscriptions: vec![
                ver_sub,
                file_src_sub,
                lang_sub,
                accent_sub,
                backdrop_sub,
                backdrop_opacity_sub,
                java_mode_sub,
                xmx_sub,
                xms_sub,
            ],
        }
    }

    fn build_sidebar(&self, cx: &mut Context<Self>) -> SidebarNav {
        let active = self.section;
        let items = [
            (
                "set-nav-general",
                t!("settings.cat_general").to_string(),
                IconName::SlidersHorizontal,
                SettingsSection::General,
            ),
            (
                "set-nav-download",
                t!("settings.cat_download").to_string(),
                IconName::Download,
                SettingsSection::Download,
            ),
            (
                "set-nav-language",
                t!("settings.cat_language").to_string(),
                IconName::Languages,
                SettingsSection::Language,
            ),
            (
                "set-nav-performance",
                t!("settings.cat_performance").to_string(),
                IconName::Gauge,
                SettingsSection::Performance,
            ),
            (
                "set-nav-java",
                t!("settings.cat_java").to_string(),
                IconName::Coffee,
                SettingsSection::Java,
            ),
            (
                "set-nav-theme",
                t!("settings.cat_theme").to_string(),
                IconName::Palette,
                SettingsSection::Theme,
            ),
            (
                "set-nav-about",
                t!("settings.cat_about").to_string(),
                IconName::Info,
                SettingsSection::About,
            ),
        ];

        let nav_items = items
            .into_iter()
            .map(|(id, label, icon, sec)| {
                let entity = cx.entity().clone();
                SidebarNavItem::new(id, label)
                    .icon(icon)
                    .active(active == sec)
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |this, cx| {
                            if this.section != sec {
                                this.section = sec;
                                cx.notify();
                            }
                        });
                    })
            })
            .collect();

        SidebarNav::new(vec![SidebarNavGroup::unlabelled(nav_items)])
    }
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (sec_opacity, sec_offset_y) = keyed_entrance(
            "settings-section-transition",
            self.section,
            0,
            6.0,
            190,
            window,
            cx,
        );
        let body = match self.section {
            SettingsSection::General => {
                general::render_general_section(self, cx).into_any_element()
            }
            SettingsSection::Download => {
                download::render_download_section(self, cx).into_any_element()
            }
            SettingsSection::Language => {
                runtime_sections::render_language_section(self, cx).into_any_element()
            }
            SettingsSection::Performance => {
                performance::render_performance_section(self, cx).into_any_element()
            }
            SettingsSection::Java => {
                runtime_sections::render_java_section(self, cx).into_any_element()
            }
            SettingsSection::Theme => {
                appearance_about::render_theme_section(self, cx).into_any_element()
            }
            SettingsSection::About => appearance_about::render_about_section(cx).into_any_element(),
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_row()
            .overflow_hidden()
            .child(self.build_sidebar(cx))
            .child(
                div()
                    .id("settings-main-scroll")
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .overflow_y_scroll()
                    .p(px(LayoutTokens::PAGE_PADDING))
                    .child(
                        div()
                            .max_w(px(LayoutTokens::SETTINGS_MAX_W))
                            .flex()
                            .flex_col()
                            .opacity(sec_opacity)
                            .mt(sec_offset_y)
                            .child(body),
                    ),
            )
    }
}
