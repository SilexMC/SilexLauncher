//! SilexLauncher 桌面端主界面壳层视图（v0.1 地基骨架）。

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::label::Label;
use gpui_kit::*;
use rust_i18n::t;

use crate::i18n::{self, AppLocale};

/// 启动器根视图壳层。
pub(crate) struct LauncherShell {
    locale: AppLocale,
}

impl LauncherShell {
    /// 构造默认根视图并同步应用初始语言。
    pub(crate) fn new(initial_locale: AppLocale) -> Self {
        i18n::apply_locale(initial_locale);
        Self {
            locale: initial_locale,
        }
    }

    /// 切换界面语言并通知 GPUI 重新渲染。
    fn toggle_locale(&mut self, cx: &mut Context<Self>) {
        self.locale = self.locale.toggled();
        i18n::apply_locale(self.locale);
        cx.notify();
    }
}

impl Render for LauncherShell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .items_center()
            .justify_center()
            .gap_4()
            .p_8()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(Label::new(t!("app.title").to_string()))
                    .child(Label::new(t!("app.subtitle").to_string()))
                    .child(Label::new(t!("app.stage_badge").to_string())),
            )
            .child(
                div()
                    .max_w(px(560.0))
                    .child(Label::new(t!("app.description").to_string())),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_4()
                    .child(Label::new(t!("app.current_locale").to_string()))
                    .child(
                        Button::new("toggle-locale")
                            .primary()
                            .label(t!("app.switch_language").to_string())
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                this.toggle_locale(cx);
                            })),
                    ),
            )
    }
}
