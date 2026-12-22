//! SilexLauncher 应用主壳层视图（`LauncherShell`）。
//!
//! 负责组装 56px 顶部一体化胶囊导航栏、主工作区路由画布以及全局浮层
//! （Toast 通知栈与活跃下载指示器），并订阅子域状态实体刷新。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::{
    AnyElement, AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled,
    Subscription, Window, div, px,
};
use rust_i18n::t;

use crate::components::{EmptyState, SectionCard, StatusBadge, Tone};
use crate::pages::accounts::{AddAccountModal, render_account_popover};
use crate::pages::downloads::DownloadsPage;
use crate::pages::home::render_home_page;
use crate::pages::versions::VersionsPage;
use crate::state::{AppState, NavRoute, ToastKind};
use crate::theme::{LayoutTokens, SilexTheme};
use crate::ui::header::render_top_header;
use crate::ui::overlays::{render_download_activity_indicator, render_toast_stack};

/// 启动器桌面根视图壳层。
pub(crate) struct LauncherShell {
    add_account_modal: Entity<AddAccountModal>,
    versions_page: Entity<VersionsPage>,
    downloads_page: Entity<DownloadsPage>,
    _subscriptions: Vec<Subscription>,
}

impl LauncherShell {
    /// 构造根视图并建立对各业务域状态实体的自动重绘订阅。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (accounts, versions, downloads, logs) = {
            let app = cx.global::<AppState>();
            (
                app.accounts.clone(),
                app.versions.clone(),
                app.downloads.clone(),
                app.logs.clone(),
            )
        };

        let add_account_modal = cx.new(|cx| AddAccountModal::new(window, cx));
        let versions_page = cx.new(|cx| VersionsPage::new(window, cx));
        let downloads_page = cx.new(|cx| DownloadsPage::new(window, cx));
        let subscriptions = vec![
            cx.observe(&accounts, |_, _, cx| cx.notify()),
            cx.observe(&versions, |_, _, cx| cx.notify()),
            cx.observe(&downloads, |_, _, cx| cx.notify()),
            cx.observe(&logs, |_, _, cx| cx.notify()),
        ];

        Self {
            add_account_modal,
            versions_page,
            downloads_page,
            _subscriptions: subscriptions,
        }
    }

    fn render_active_route(&self, cx: &mut Context<Self>) -> AnyElement {
        let route = cx.global::<AppState>().route;
        if route == NavRoute::Home {
            return render_home_page(cx).into_any_element();
        }
        if route == NavRoute::Versions {
            return self.versions_page.clone().into_any_element();
        }
        if route == NavRoute::Downloads {
            return self.downloads_page.clone().into_any_element();
        }
        let (icon, title, subtitle) = match route {
            NavRoute::Home | NavRoute::Versions | NavRoute::Downloads => unreachable!(),
            NavRoute::Settings => (
                IconName::Settings,
                t!("settings.title").to_string(),
                t!("app.subtitle").to_string(),
            ),
        };

        let theme = SilexTheme::current(cx);
        let locale_label = t!("app.current_locale").to_string();
        let mode_label = if theme.mode.is_dark() {
            t!("theme.dark").to_string()
        } else {
            t!("theme.light").to_string()
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .p(px(LayoutTokens::PAGE_PADDING))
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(
                SectionCard::new()
                    .title(title.clone())
                    .subtitle(subtitle)
                    .header_right(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(StatusBadge::new(mode_label).tone(Tone::Accent).with_dot())
                            .child(StatusBadge::new(locale_label).tone(Tone::Neutral)),
                    )
                    .child(
                        EmptyState::new(icon, title)
                            .description(t!("common.coming_soon").to_string())
                            .action(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        Button::new("shell-toggle-locale")
                                            .primary()
                                            .label(t!("app.switch_language").to_string())
                                            .on_click(|_, _, cx| {
                                                let next = cx.global::<AppState>().locale.toggled();
                                                AppState::set_locale(cx, next);
                                            }),
                                    )
                                    .child(
                                        Button::new("shell-toggle-theme")
                                            .label(if theme.mode.is_dark() {
                                                t!("theme.light").to_string()
                                            } else {
                                                t!("theme.dark").to_string()
                                            })
                                            .on_click(|_, _, cx| {
                                                let cur = SilexTheme::current(cx);
                                                AppState::set_theme(
                                                    cx,
                                                    cur.mode.toggled(),
                                                    cur.accent,
                                                );
                                                AppState::push_toast(
                                                    cx,
                                                    ToastKind::Success,
                                                    t!("settings.theme_mode").to_string(),
                                                );
                                            }),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for LauncherShell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(tokens.bg_window)
            .text_color(tokens.text_primary)
            .overflow_hidden()
            .child(render_top_header(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .bg(tokens.bg_canvas)
                    .overflow_hidden()
                    .child(self.render_active_route(cx)),
            )
            .child(render_download_activity_indicator(cx))
            .child(render_account_popover(cx))
            .child(self.add_account_modal.clone())
            .child(render_toast_stack(cx))
    }
}
