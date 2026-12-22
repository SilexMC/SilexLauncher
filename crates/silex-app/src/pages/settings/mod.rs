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
use gpui_kit::component::input::InputState;
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use rust_i18n::t;
use silex_core::config::{MirrorPolicy, ProxyConfig};

use crate::components::{SidebarNav, SidebarNavGroup, SidebarNavItem};
use crate::state::AppState;
use crate::theme::LayoutTokens;

/// 全局设置页左侧 7 项分类导航。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SettingsSection {
    /// 通用（游戏目录、全局版本隔离、启动器日志）。
    #[default]
    General,
    /// 下载（镜像策略、并发数、网络代理）。
    Download,
    /// 语言（中英文热切换）。
    Language,
    /// 性能（全局内存策略说明）。
    Performance,
    /// Java（自动探测列表与手动导入验证）。
    Java,
    /// 主题（明暗外观与 8 种强调色）。
    Theme,
    /// 关于（版本信息、MIT 协议与技术栈致谢）。
    About,
}

/// 持有自定义镜像、代理与运行时预览状态的全局设置页视图实体。
pub(crate) struct SettingsPage {
    pub(crate) section: SettingsSection,
    pub(crate) mirror_url_input: Entity<InputState>,
    pub(crate) mirror_fallback_official: bool,
    pub(crate) proxy_url_input: Entity<InputState>,
    /// 性能页是否采用自动内存分配模式。
    pub(crate) memory_auto: bool,
    /// 性能页自定义最大内存（MiB）。
    pub(crate) memory_max_mb: u32,
    /// 性能页自定义最小内存（MiB）。
    pub(crate) memory_min_mb: u32,
    /// 性能页 `-Xmx` 滑块状态（单位 GiB）。
    pub(crate) xmx_slider: Entity<SliderState>,
    /// 性能页 `-Xms` 滑块状态（单位 GiB）。
    pub(crate) xms_slider: Entity<SliderState>,
    /// 性能页「高级启动选项」折叠卡展开态。
    pub(crate) advanced_launch_open: bool,
    /// Java 页是否采用自动选择模式。
    pub(crate) java_auto: bool,
    /// Java 页手动模式下当前选中的可执行文件路径。
    pub(crate) selected_java_path: Option<PathBuf>,
    _subscriptions: Vec<Subscription>,
}

impl SettingsPage {
    /// 构造全局设置页实体并从当前 [`silex_core::config::AppConfig`] 初始化输入草稿。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (initial_mirror_url, initial_fallback, initial_proxy_url, versions) = {
            let app = cx.global::<AppState>();
            let (m_url, m_fb) = match &app.config.mirror {
                MirrorPolicy::Custom {
                    base_url,
                    fallback_official,
                } => (base_url.clone(), *fallback_official),
                _ => (String::new(), true),
            };
            let p_url = match &app.config.proxy {
                ProxyConfig::Custom { url } => url.clone(),
                _ => String::new(),
            };
            (m_url, m_fb, p_url, app.versions.clone())
        };

        let mirror_url_input = cx.new(|cx| {
            let mut state = InputState::new(window, cx)
                .placeholder(t!("settings.mirror_custom_placeholder").to_string());
            if !initial_mirror_url.is_empty() {
                state.set_value(initial_mirror_url, window, cx);
            }
            state
        });

        let proxy_url_input = cx.new(|cx| {
            let mut state = InputState::new(window, cx)
                .placeholder(t!("settings.proxy_url_placeholder").to_string());
            if !initial_proxy_url.is_empty() {
                state.set_value(initial_proxy_url, window, cx);
            }
            state
        });

        let xmx_slider = cx.new(|_| {
            SliderState::new()
                .min(1.0)
                .max(12.0)
                .step(0.5)
                .default_value(4.0)
        });
        let xms_slider = cx.new(|_| {
            SliderState::new()
                .min(0.25)
                .max(8.0)
                .step(0.25)
                .default_value(0.5)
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
            mirror_url_input,
            mirror_fallback_official: initial_fallback,
            proxy_url_input,
            memory_auto: true,
            memory_max_mb: 4096,
            memory_min_mb: 512,
            xmx_slider,
            xms_slider,
            advanced_launch_open: false,
            java_auto: true,
            selected_java_path: None,
            _subscriptions: vec![ver_sub, xmx_sub, xms_sub],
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.section {
            SettingsSection::General => general::render_general_section(cx).into_any_element(),
            SettingsSection::Download => {
                download::render_download_section(self, cx).into_any_element()
            }
            SettingsSection::Language => {
                runtime_sections::render_language_section(cx).into_any_element()
            }
            SettingsSection::Performance => {
                performance::render_performance_section(self, cx).into_any_element()
            }
            SettingsSection::Java => {
                runtime_sections::render_java_section(self, cx).into_any_element()
            }
            SettingsSection::Theme => appearance_about::render_theme_section(cx).into_any_element(),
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
                            .child(body),
                    ),
            )
    }
}
