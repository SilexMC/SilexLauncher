//! 通用确认与表单模态弹窗容器（`ModalDialog`）。
//!
//! 提供统一的全屏半透明遮罩（`surface_scrim`）、居中抬升弹窗表面（`surface_modal`）、
//! 标题栏关闭钮与底部操作栏，不夹带任何业务逻辑。

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled,
    Window, div, px,
};

use crate::ui::theme::{LayoutTokens, SilexTheme};
use crate::ui::widgets::motion::mount_entrance;

type CloseHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 通用居中模态弹窗骨架。
#[derive(IntoElement)]
#[allow(dead_code)]
pub(crate) struct ModalDialog {
    id: ElementId,
    title: SharedString,
    width_px: f32,
    on_close: Option<CloseHandler>,
    body: Vec<AnyElement>,
    footer: Vec<AnyElement>,
}

#[allow(dead_code)]
impl ModalDialog {
    /// 构造模态弹窗骨架。
    pub(crate) fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            width_px: 440.0,
            on_close: None,
            body: Vec::new(),
            footer: Vec::new(),
        }
    }

    /// 自定义弹窗宽度（默认 440px）。
    pub(crate) fn width(mut self, width_px: f32) -> Self {
        self.width_px = width_px.max(280.0);
        self
    }

    /// 绑定关闭按钮与遮罩点击关闭回调。
    pub(crate) fn on_close(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// 追加弹窗主体内容元素。
    pub(crate) fn child(mut self, element: impl IntoElement) -> Self {
        self.body.push(element.into_any_element());
        self
    }

    /// 追加底部操作栏按钮元素。
    pub(crate) fn footer_action(mut self, element: impl IntoElement) -> Self {
        self.footer.push(element.into_any_element());
        self
    }
}

impl RenderOnce for ModalDialog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        let backdrop_close = self.on_close.clone();
        let button_close = self.on_close;
        let has_footer = !self.footer.is_empty();
        let (opacity, offset_y) = mount_entrance(self.id.clone(), 12.0, 220, window, cx);

        div()
            .id(self.id)
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(tokens.surface_scrim.opacity(opacity))
            .when_some(backdrop_close, |el, cb| {
                el.on_click(move |event, window, cx| cb(event, window, cx))
            })
            .child(
                div()
                    .w(px(self.width_px))
                    .max_w(px(640.0))
                    .flex()
                    .flex_col()
                    .opacity(opacity)
                    .mt(offset_y)
                    .bg(tokens.surface_modal)
                    .border_1()
                    .border_color(tokens.border_strong)
                    .rounded(LayoutTokens::radius_hero())
                    .shadow(tokens.shadow_window())
                    .overflow_hidden()
                    // 阻断点击穿透至遮罩层。
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .px(px(20.0))
                            .pt(px(18.0))
                            .pb(px(8.0))
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.text_strong)
                                    .child(self.title),
                            )
                            .when_some(button_close, |row, cb| {
                                row.child(
                                    div()
                                        .id("modal-close-btn")
                                        .size(px(28.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(LayoutTokens::radius_xs())
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(tokens.surface_item_hover))
                                        .on_click(move |event, window, cx| {
                                            cx.stop_propagation();
                                            cb(event, window, cx);
                                        })
                                        .child(
                                            Icon::new(IconName::X)
                                                .size(px(15.0))
                                                .text_color(tokens.text_secondary),
                                        ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .px(px(20.0))
                            .py(px(10.0))
                            .when(!has_footer, |el| el.pb(px(18.0)))
                            .children(self.body),
                    )
                    .when(has_footer, |dialog| {
                        dialog.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_end()
                                .gap(px(8.0))
                                .px(px(20.0))
                                .pt(px(8.0))
                                .pb(px(18.0))
                                .children(self.footer),
                        )
                    }),
            )
    }
}
