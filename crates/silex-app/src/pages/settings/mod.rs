//! 全局设置页（左侧 `192px` 极简窄栏 + 7 项分组设置卡片流）。
//!
//! 严格对照冻结原型 `DesignPrototype/src/pages/settings.ts` 与 `docs/reference/specs/ui-design.md` 实现，
//! 所有配置项修改即时生效并经 `state::settings` 自动原子持久化至 `config.toml`。

mod appearance_about;
mod download;
mod general;
mod init;
mod java_download;
mod performance;
mod runtime_sections;
mod storage;
mod update;

use std::path::PathBuf;
use std::time::Instant;

use silex_content::cache::CacheStats;
use silex_core::java::JavaRuntimeSource;
use silex_core::platform::memory::SystemMemoryInfo;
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

use crate::components::motion::keyed_entrance;
use crate::components::{SidebarNav, SidebarNavGroup, SidebarNavItem};
use crate::i18n::AppLocale;
use crate::state::AppState;
use crate::state::instances::resources::maintenance as res_maintenance;
use crate::theme::LayoutTokens;

/// 全局设置页左侧 7 项分类导航。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SettingsSection {
    /// 通用（游戏目录、全局资源库统计与启动器日志）。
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
    /// 更新（手动检查 GitHub Releases 并下载更新）。
    Update,
}

/// 持有设置页交互控件状态的视图实体。
pub(crate) struct SettingsPage {
    pub(crate) section: SettingsSection,
    // General
    pub(crate) diagnostic_log: bool,
    pub(crate) remote_cache_stats: Option<CacheStats>,
    pub(crate) remote_cache_loading: bool,
    pub(crate) remote_cache_clearing: bool,
    // Download
    pub(crate) mirror_url_input: Entity<InputState>,
    pub(crate) mirror_fallback_official: bool,
    pub(crate) file_source_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) version_list_source_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) auto_select_new_instance: bool,
    pub(crate) community_source_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) community_format_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) mod_list_style_select: Entity<SelectState<SearchableVec<SharedString>>>,
    // Language
    pub(crate) language_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) game_language_sync_select: Entity<SelectState<SearchableVec<SharedString>>>,
    // Launch (原 Performance)
    pub(crate) memory_auto: bool,
    pub(crate) memory_max_mb: u32,
    pub(crate) memory_min_mb: u32,
    pub(crate) sys_memory: Option<SystemMemoryInfo>,
    pub(crate) sys_memory_updated_at: Instant,
    pub(crate) xmx_slider: Entity<SliderState>,
    pub(crate) xms_slider: Entity<SliderState>,
    pub(crate) window_size_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) window_size_custom: bool,
    pub(crate) window_width_input: Entity<InputState>,
    pub(crate) window_height_input: Entity<InputState>,
    pub(crate) launcher_visibility_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) custom_info_input: Entity<InputState>,
    pub(crate) jvm_args_input: Entity<InputState>,
    pub(crate) game_args_input: Entity<InputState>,
    pub(crate) pre_launch_cmd_input: Entity<InputState>,
    pub(crate) launch_options_open: bool,
    pub(crate) advanced_launch_open: bool,
    // Java
    pub(crate) java_auto: bool,
    pub(crate) java_mode_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) selected_java_path: Option<PathBuf>,
    pub(crate) java_download_open: bool,
    pub(crate) java_download_source: JavaRuntimeSource,
    pub(crate) java_source_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) java_highlighted_major: Option<u32>,
    // Theme
    pub(crate) follow_system_theme: bool,
    pub(crate) accent_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) backdrop_select: Entity<SelectState<SearchableVec<SharedString>>>,
    pub(crate) backdrop_opacity_slider: Entity<SliderState>,
    // Update
    pub(crate) update_state: update::UpdaterUiState,
    pub(crate) update_include_prerelease: bool,
    pub(crate) update_cancel_token: Option<CancellationToken>,
    pub(super) last_locale: AppLocale,
    pub(super) _subscriptions: Vec<Subscription>,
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
                let entity = cx.entity().clone();
                SidebarNavItem::new(id, label)
                    .icon(icon)
                    .active(active == sec)
                    .on_click(move |_, _, cx| {
                        let changed = entity.update(cx, |this, cx| {
                            if this.section != sec {
                                this.section = sec;
                                cx.notify();
                                true
                            } else {
                                false
                            }
                        });
                        if changed && sec == SettingsSection::General {
                            res_maintenance::refresh_library_stats(cx);
                            storage::refresh_remote_cache_stats(entity.clone(), cx);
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
            self.java_download_open = true;
            self.java_highlighted_major = Some(required_major);
        }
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
                performance::render_performance_section(self, window, cx).into_any_element()
            }
            SettingsSection::Java => {
                runtime_sections::render_java_section(self, window, cx).into_any_element()
            }
            SettingsSection::Theme => {
                appearance_about::render_theme_section(self, cx).into_any_element()
            }
            SettingsSection::About => appearance_about::render_about_section(cx).into_any_element(),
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
