//! 添加账号弹窗：离线账号标签页。

use gpui_kit::{App, IntoElement, ParentElement, Styled, Window, div, px};

use super::{AddAccountModal, recessed_input};
use crate::ui::theme::SilexTheme;

impl AddAccountModal {
    pub(super) fn render_offline_tab(&self, window: &Window, cx: &App) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .pt(px(6.0))
            .child(recessed_input(&self.offline_name, None, tokens, window, cx))
    }
}
