//! 全局设置页（左侧 `192px` 极简窄栏 + 7 项分组设置卡片流）。
//!
//! 严格对照冻结原型 `DesignPrototype/src/pages/settings.ts` 与 `docs/specs/ui-design.md` 实现，
//! 所有配置项修改即时生效并经 `state::settings` 自动原子持久化至 `config.toml`。

mod appearance_about;
mod download;
mod general;
mod runtime_sections;

use gpui_kit::component::input::InputState;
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

/// 持有自定义镜像与代理输入状态的全局设置页视图实体。
pub(crate) struct SettingsPage {
    pub(crate) section: SettingsSection,
    pub(crate) mirror_url_input: Entity<InputState>,
    pub(crate) mirror_fallback_official: bool,
    pub(crate) proxy_url_input: Entity<InputState>,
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

        let ver_sub = cx.observe(&versions, |_, _, cx| cx.notify());

        Self {
            section: SettingsSection::General,
            mirror_url_input,
            mirror_fallback_official: initial_fallback,
            proxy_url_input,
            _subscriptions: vec![ver_sub],
        }
    }

    fn build_sidebar(&self, cx: &mut Context<Self>) -> SidebarNav {
        let active = self.section;
        let items = [
            (
                "set-nav-general",
                t!("settings.cat_general").to_string(),
                SettingsSection::General,
            ),
            (
                "set-nav-download",
                t!("settings.cat_download").to_string(),
                SettingsSection::Download,
            ),
            (
                "set-nav-language",
                t!("settings.cat_language").to_string(),
                SettingsSection::Language,
            ),
            (
                "set-nav-performance",
                t!("settings.cat_performance").to_string(),
                SettingsSection::Performance,
            ),
            (
                "set-nav-java",
                t!("settings.cat_java").to_string(),
                SettingsSection::Java,
            ),
            (
                "set-nav-theme",
                t!("settings.cat_theme").to_string(),
                SettingsSection::Theme,
            ),
            (
                "set-nav-about",
                t!("settings.cat_about").to_string(),
                SettingsSection::About,
            ),
        ];

        let nav_items = items
            .into_iter()
            .map(|(id, label, sec)| {
                let entity = cx.entity().clone();
                SidebarNavItem::new(id, label)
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
                runtime_sections::render_performance_section(cx).into_any_element()
            }
            SettingsSection::Java => runtime_sections::render_java_section(cx).into_any_element(),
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
                    .child(div().max_w(px(720.0)).flex().flex_col().child(body)),
            )
    }
}
