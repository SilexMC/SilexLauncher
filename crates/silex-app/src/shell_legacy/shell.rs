//! SilexLauncher 应用主壳层视图（`LauncherShell`）。
//!
//! 负责组装 56px 顶部一体化胶囊导航栏、主工作区路由画布以及全局浮层
//! （Toast 通知栈），并订阅子域状态实体刷新。

use gpui_kit::{
    AnyElement, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Subscription, Window, WindowVisibility, div,
};

use crate::app::toast::render_toast_stack;
use crate::features::accounts::{AccountStoreGlobal, AddAccountModal, render_account_popover};
use crate::features::downloads::DownloadsPage;
use crate::features::home::render_home_page;
use crate::features::session::LogStoreGlobal;
use crate::features::settings::SettingsPage;
use crate::features::wardrobe::WardrobePage;
use crate::pages::instances::InstancesPage;
use crate::shell_legacy::header::render_top_header;
use crate::state::{AppState, NavRoute};
use crate::ui::theme::{SilexTheme, WindowBackdropMode};
use crate::ui::widgets::motion::keyed_entrance;

/// 启动器桌面根视图壳层。
pub(crate) struct LauncherShell {
    bg_focus_handle: FocusHandle,
    add_account_modal: Entity<AddAccountModal>,
    versions_page: Entity<InstancesPage>,
    downloads_page: Entity<DownloadsPage>,
    settings_page: Entity<SettingsPage>,
    wardrobe_page: Entity<WardrobePage>,
    last_route: NavRoute,
    applied_backdrop: WindowBackdropMode,
    _subscriptions: Vec<Subscription>,
}

impl LauncherShell {
    /// 构造根视图并建立对各业务域状态实体的自动重绘订阅。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        AppState::sync_system_theme_if_following(cx, window.appearance());
        let initial_backdrop = SilexTheme::current(cx).backdrop;
        window.set_background_appearance(initial_backdrop.to_gpui());
        let (accounts, versions, downloads, logs) = {
            let app = cx.global::<AppState>();
            (
                AccountStoreGlobal::entity(cx),
                app.instances.clone(),
                crate::features::downloads::DownloadStoreGlobal::entity(cx),
                LogStoreGlobal::entity(cx),
            )
        };

        let add_account_modal = cx.new(|cx| AddAccountModal::new(window, cx));
        let versions_page = cx.new(|cx| InstancesPage::new(window, cx));
        let downloads_page = cx.new(|cx| DownloadsPage::new(window, cx));
        let settings_page = cx.new(|cx| SettingsPage::new(window, cx));
        let wardrobe_page = cx.new(|cx| WardrobePage::new(window, cx));
        let initial_route = cx.global::<AppState>().route;
        let subscriptions = vec![
            cx.observe(&accounts, |_, _, cx| cx.notify()),
            cx.observe(&versions, |_, _, cx| cx.notify()),
            cx.observe(&downloads, |_, _, cx| cx.notify()),
            cx.observe(&logs, |_, _, cx| cx.notify()),
            cx.observe_window_appearance(window, |_, window, cx| {
                AppState::sync_system_theme_if_following(cx, window.appearance());
            }),
            cx.observe_window_visibility(window, |_, visibility, _, cx| {
                if visibility == WindowVisibility::Hidden {
                    crate::infra::allocator::collect(true);
                    let _ = crate::infra::runtime::TokioRuntime::spawn(cx, async {
                        crate::infra::allocator::collect(true);
                    });
                }
            }),
        ];

        Self {
            bg_focus_handle: cx.focus_handle().tab_stop(false),
            add_account_modal,
            versions_page,
            downloads_page,
            settings_page,
            wardrobe_page,
            last_route: initial_route,
            applied_backdrop: initial_backdrop,
            _subscriptions: subscriptions,
        }
    }

    fn render_active_route(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match cx.global::<AppState>().route {
            NavRoute::Home => render_home_page(window, cx).into_any_element(),
            NavRoute::Instances => self.versions_page.clone().into_any_element(),
            NavRoute::Downloads => self.downloads_page.clone().into_any_element(),
            NavRoute::Settings => self.settings_page.clone().into_any_element(),
            NavRoute::Wardrobe => self.wardrobe_page.clone().into_any_element(),
        }
    }
}

impl Render for LauncherShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = SilexTheme::current(cx);
        if self.applied_backdrop != theme.backdrop {
            // Windows 上 GPUI 的 `Blurred` 走 `SetWindowCompositionAttribute(ACCENT_ENABLE_ACRYLICBLURBEHIND)`，
            // 而 `Mica`/`MicaAlt` 走 `DwmSetWindowAttribute(DWMWA_SYSTEMBACKDROP_TYPE)` 且不会清除旧的 Accent 状态，
            // 导致从毛玻璃切到云母时被残留的 Acrylic 遮盖。先切一次 `Opaque` 重置为 `ACCENT_DISABLED` 再应用云母即可立即生效。
            if self.applied_backdrop == WindowBackdropMode::Blurred
                && matches!(
                    theme.backdrop,
                    WindowBackdropMode::Mica | WindowBackdropMode::MicaAlt
                )
            {
                window.set_background_appearance(gpui_kit::WindowBackgroundAppearance::Opaque);
            }
            window.set_background_appearance(theme.backdrop.to_gpui());
            self.applied_backdrop = theme.backdrop;
        }
        let tokens = theme.tokens;
        let active_route = cx.global::<AppState>().route;
        if self.last_route == NavRoute::Wardrobe && active_route != NavRoute::Wardrobe {
            self.wardrobe_page
                .update(cx, |page, cx| page.release(window, cx));
        }
        self.last_route = active_route;
        let (route_opacity, route_offset_y) = keyed_entrance(
            "shell-route-transition",
            active_route,
            0,
            8.0,
            220,
            window,
            cx,
        );

        div()
            .relative()
            .size_full()
            .track_focus(&self.bg_focus_handle)
            .flex()
            .flex_col()
            .bg(tokens.bg_window)
            .text_color(tokens.text_primary)
            .overflow_hidden()
            .child(render_top_header(window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .bg(tokens.bg_canvas)
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .flex()
                            .flex_col()
                            .opacity(route_opacity)
                            .mt(route_offset_y)
                            .child(self.render_active_route(window, cx)),
                    ),
            )
            .child(render_account_popover(window, cx))
            .child(self.add_account_modal.clone())
            .child(render_toast_stack(window, cx))
    }
}
