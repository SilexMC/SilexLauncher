//! 全局设置页（左侧 `192px` 极简窄栏 + 7 项分组设置卡片流）。
//!
//! 严格对照冻结原型 `DesignPrototype/src/pages/settings.ts` 与 `docs/reference/specs/ui-design.md` 实现，
//! 所有配置项修改即时生效并经 `features::settings::store` 自动原子持久化至 `config.toml`。

mod about;
mod general;
mod init;
mod performance;
mod runtime_view;
mod storage;
pub(crate) mod store;
mod update;

use std::path::PathBuf;
use std::time::Instant;

use silex_content::cache::CacheStats;
use silex_core::java::JavaRuntimeSource;
use silex_core::sys::memory::SystemMemoryInfo;
use tokio_util::sync::CancellationToken;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::component::select::{SearchableVec, SelectState};
use gpui_kit::component::slider::SliderState;
use gpui_kit::{
    Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use rust_i18n::t;

use crate::app::AppState;
use crate::features::instances::resources::maintenance as res_maintenance;
use crate::infra::i18n::AppLocale;
use crate::ui::theme::LayoutTokens;
use crate::ui::widgets::motion::{EntranceMotion, keyed_entrance};
use crate::ui::widgets::{SidebarNav, SidebarNavGroup, SidebarNavItem};

pub(crate) use crate::app::SettingsSection;

/// 「通用」分区交互状态（诊断日志开关与远程资源缓存统计）。
struct GeneralSettingsState {
    diagnostic_log: bool,
    remote_cache_stats: Option<CacheStats>,
    remote_cache_loading: bool,
    remote_cache_clearing: bool,
}

/// 「下载」分区交互状态（镜像策略与社区资源选项）。
struct DownloadSettingsState {
    mirror_url_input: Entity<InputState>,
    mirror_fallback_official: bool,
    file_source_select: Entity<SelectState<SearchableVec<SharedString>>>,
    version_list_source_select: Entity<SelectState<SearchableVec<SharedString>>>,
    auto_select_new_instance: bool,
    community_source_select: Entity<SelectState<SearchableVec<SharedString>>>,
    community_format_select: Entity<SelectState<SearchableVec<SharedString>>>,
    mod_list_style_select: Entity<SelectState<SearchableVec<SharedString>>>,
}

/// 「语言」分区交互状态（界面语言与游戏语言同步策略）。
struct LanguageSettingsState {
    language_select: Entity<SelectState<SearchableVec<SharedString>>>,
    game_language_sync_select: Entity<SelectState<SearchableVec<SharedString>>>,
}

/// 「启动」分区可折叠卡片的展开状态。
#[derive(Debug, Clone, Copy, Default)]
struct LaunchCardAccordions {
    launch_options: bool,
    advanced_launch: bool,
}

/// 「启动」分区交互状态（内存分配、窗口尺寸与高级启动参数）。
struct LaunchSettingsState {
    memory_auto: bool,
    memory_max_mb: u32,
    memory_min_mb: u32,
    sys_memory: Option<SystemMemoryInfo>,
    sys_memory_updated_at: Instant,
    xmx_slider: Entity<SliderState>,
    xms_slider: Entity<SliderState>,
    window_size_select: Entity<SelectState<SearchableVec<SharedString>>>,
    window_size_custom: bool,
    window_width_input: Entity<InputState>,
    window_height_input: Entity<InputState>,
    launcher_visibility_select: Entity<SelectState<SearchableVec<SharedString>>>,
    custom_info_input: Entity<InputState>,
    jvm_args_input: Entity<InputState>,
    game_args_input: Entity<InputState>,
    pre_launch_cmd_input: Entity<InputState>,
    cards: LaunchCardAccordions,
}

/// 「Java」分区交互状态（探测模式、当前路径与托管运行时下载面板）。
struct JavaSettingsState {
    java_auto: bool,
    java_mode_select: Entity<SelectState<SearchableVec<SharedString>>>,
    selected_java_path: Option<PathBuf>,
    java_download_open: bool,
    java_download_source: JavaRuntimeSource,
    java_source_select: Entity<SelectState<SearchableVec<SharedString>>>,
    java_highlighted_major: Option<u32>,
}

/// 「主题」分区交互状态（深浅色跟随、强调色与窗口材质）。
struct ThemeSettingsState {
    follow_system_theme: bool,
    accent_select: Entity<SelectState<SearchableVec<SharedString>>>,
    backdrop_select: Entity<SelectState<SearchableVec<SharedString>>>,
    backdrop_opacity_slider: Entity<SliderState>,
}

/// 「更新」分区交互状态（更新状态机、预发布通道开关与取消令牌）。
struct UpdaterSettingsState {
    state: update::UpdaterUiState,
    include_prerelease: bool,
    cancel_token: Option<CancellationToken>,
}

/// 持有设置页交互控件状态的视图实体。
pub(crate) struct SettingsPage {
    section: SettingsSection,
    general: GeneralSettingsState,
    download: DownloadSettingsState,
    language: LanguageSettingsState,
    launch: LaunchSettingsState,
    java: JavaSettingsState,
    theme: ThemeSettingsState,
    updater: UpdaterSettingsState,
    last_locale: AppLocale,
    _subscriptions: Vec<Subscription>,
}

impl SettingsPage {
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
                "set-nav-performance",
                t!("settings.cat_performance").to_string(),
                IconName::Play,
                SettingsSection::Performance,
            ),
            (
                "set-nav-java",
                t!("settings.cat_java").to_string(),
                IconName::Coffee,
                SettingsSection::Java,
            ),
            (
                "set-nav-download",
                t!("settings.cat_download").to_string(),
                IconName::Download,
                SettingsSection::Download,
            ),
            (
                "set-nav-theme",
                t!("settings.cat_theme").to_string(),
                IconName::Palette,
                SettingsSection::Theme,
            ),
            (
                "set-nav-language",
                t!("settings.cat_language").to_string(),
                IconName::Languages,
                SettingsSection::Language,
            ),
            (
                "set-nav-about",
                t!("settings.cat_about").to_string(),
                IconName::Info,
                SettingsSection::About,
            ),
            (
                "set-nav-update",
                t!("settings.cat_update").to_string(),
                IconName::RefreshCw,
                SettingsSection::Update,
            ),
        ];

        let nav_items = items
            .into_iter()
            .map(|(id, label, icon, sec)| {
                let entity = cx.entity();
                SidebarNavItem::new(id, label)
                    .icon(icon)
                    .active(active == sec)
                    .on_click(move |_, _, cx| {
                        let changed = entity.update(cx, |this, cx| {
                            if this.section != sec {
                                this.section = sec;
                                if sec == SettingsSection::General {
                                    storage::refresh_remote_cache_stats(this, cx);
                                }
                                cx.notify();
                                true
                            } else {
                                false
                            }
                        });
                        if changed && sec == SettingsSection::General {
                            res_maintenance::refresh_library_stats(cx);
                        }
                    })
            })
            .collect();

        SidebarNav::new(vec![SidebarNavGroup::unlabelled(nav_items)])
    }
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_locale_controls(window, cx);
        if let Some(target_section) = cx.global_mut::<AppState>().pending_settings_section.take() {
            self.section = target_section;
        }
        if let Some(required_major) = cx
            .global_mut::<AppState>()
            .pending_java_download_major
            .take()
        {
            self.section = SettingsSection::Java;
            self.java.java_download_open = true;
            self.java.java_highlighted_major = Some(required_major);
        }
        let (sec_opacity, sec_offset_y) = keyed_entrance(
            "settings-section-transition",
            self.section,
            EntranceMotion::new(6.0, 190),
            window,
            cx,
        );
        let body = match self.section {
            SettingsSection::General => {
                general::render_general_section(self, cx).into_any_element()
            }
            SettingsSection::Download => {
                general::render_download_section(self, cx).into_any_element()
            }
            SettingsSection::Language => {
                runtime_view::render_language_section(self, cx).into_any_element()
            }
            SettingsSection::Performance => {
                performance::render_performance_section(self, window, cx).into_any_element()
            }
            SettingsSection::Java => {
                runtime_view::render_java_section(self, window, cx).into_any_element()
            }
            SettingsSection::Theme => general::render_theme_section(self, cx).into_any_element(),
            SettingsSection::About => about::render_about_section(cx).into_any_element(),
            SettingsSection::Update => update::render_update_section(self, cx).into_any_element(),
        };

        let lock_page_scroll = matches!(
            self.section,
            SettingsSection::About | SettingsSection::Update
        );

        let content_pane = if lock_page_scroll {
            div()
                .id("settings-main-static")
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .overflow_hidden()
                .p(px(LayoutTokens::PAGE_PADDING))
                .flex()
                .flex_col()
                .child(
                    div()
                        .w_full()
                        .max_w(px(LayoutTokens::SETTINGS_MAX_W))
                        .flex_1()
                        .min_h_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .opacity(sec_opacity)
                        .mt(sec_offset_y)
                        .child(body),
                )
        } else {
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
                )
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_row()
            .overflow_hidden()
            .child(self.build_sidebar(cx))
            .child(content_pane)
    }
}
