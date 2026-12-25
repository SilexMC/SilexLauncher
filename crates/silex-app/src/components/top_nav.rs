//! 顶部与水平导航积木：顶栏分段胶囊轨道（`TopNavTrack`）与水平子标签栏（`SubTabBar`）。
//!
//! 对应原型 `.top-nav-track` 与 `.sub-tab-bar`。

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{Spring, spring};
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, px,
};

use crate::theme::{LayoutTokens, SilexTheme, ThemeTokens};

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 顶栏分段胶囊导航单项（纯净二字标签，严禁在此叠加角标）。
#[allow(dead_code)]
pub(crate) struct PillNavItem {
    id: ElementId,
    label: SharedString,
    active: bool,
    on_click: Option<ClickHandler>,
}

#[allow(dead_code)]
impl PillNavItem {
    /// 构造顶栏胶囊导航项。
    pub(crate) fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            active: false,
            on_click: None,
        }
    }

    /// 标记当前项是否为激活态。
    pub(crate) fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// 绑定点击切换回调。
    pub(crate) fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

/// 顶栏视觉居中分段胶囊导航轨道。
#[derive(IntoElement)]
#[allow(dead_code)]
pub(crate) struct TopNavTrack {
    items: Vec<PillNavItem>,
}

#[allow(dead_code)]
impl TopNavTrack {
    /// 构造顶栏胶囊轨道。
    pub(crate) fn new(items: Vec<PillNavItem>) -> Self {
        Self { items }
    }
}

#[derive(Default)]
struct TopNavLayout {
    track_origin_x: Option<Pixels>,
    tab_rects: Vec<Option<(Pixels, Pixels)>>,
    last_active_idx: Option<usize>,
    last_target: Option<(Pixels, Pixels)>,
    moving_right: bool,
    needs_snap: bool,
}

impl RenderOnce for TopNavTrack {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        let item_count = self.items.len();
        let active_idx = self.items.iter().position(|item| item.active);

        let layout_state = window.use_keyed_state("top-nav-spring-layout", cx, |_, _| {
            Rc::new(RefCell::new(TopNavLayout::default()))
        });
        let layout_rc = layout_state.read(cx).clone();

        // 计算当前激活项相对内层轨道的 (left, width) 与运动方向
        let (target_rect, moving_right, needs_snap) = {
            let mut layout = layout_rc.borrow_mut();
            if layout.tab_rects.len() != item_count {
                layout.tab_rects.resize(item_count, None);
            }
            let rect = active_idx
                .and_then(|idx| layout.tab_rects.get(idx).copied().flatten())
                .and_then(|(x, w)| layout.track_origin_x.map(|ox| (x - ox, w)));
            if let Some((new_left, _)) = rect {
                if let Some((old_left, _)) = layout.last_target
                    && (new_left - old_left).abs() > px(0.5)
                {
                    layout.moving_right = new_left > old_left;
                }
                layout.last_target = rect;
            }
            if active_idx != layout.last_active_idx {
                layout.last_active_idx = active_idx;
            }
            let snap = std::mem::take(&mut layout.needs_snap);
            (rect, layout.moving_right, snap)
        };

        // 液态拉伸双弹簧：前缘更快更弹，后缘稍柔稍慢，快速连点自动保留速度转向
        // 语言切换 / 尺寸变化导致标签宽度变动时立即贴合，不飞出轨道
        let (left_spring, right_spring) = if needs_snap {
            (Spring::new(Duration::ZERO), Spring::new(Duration::ZERO))
        } else {
            let leading_spring = Spring::new(Duration::from_millis(240)).with_damping(0.70);
            let trailing_spring = Spring::new(Duration::from_millis(380)).with_damping(0.78);
            if moving_right {
                (trailing_spring, leading_spring)
            } else {
                (leading_spring, trailing_spring)
            }
        };

        let indicator_bounds = target_rect.map(|(to_left, to_width)| {
            let to_right = to_left + to_width;
            let anim_left = spring("top-nav-pill-left", to_left, left_spring, window, cx);
            let anim_right = spring("top-nav-pill-right", to_right, right_spring, window, cx);
            let pill_left = anim_left.min(anim_right - px(24.0));
            let pill_width = (anim_right - pill_left).max(px(24.0));
            (pill_left, pill_width)
        });
        let has_indicator = indicator_bounds.is_some();

        let track_measure_rc = layout_rc.clone();

        div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .p(px(4.0))
            .rounded(LayoutTokens::radius_pill())
            .bg(tokens.surface_pill_track)
            .border_1()
            .border_color(tokens.border_subtle)
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    // 测量内层轨道左边原点（零魔法像素偏移）
                    .child(
                        div().absolute().inset_0().child(
                            canvas(
                                move |bounds, window, _cx| {
                                    let mut layout = track_measure_rc.borrow_mut();
                                    let changed = layout.track_origin_x.is_none_or(|prev| {
                                        (prev - bounds.origin.x).abs() > px(0.5)
                                    });
                                    if changed {
                                        layout.track_origin_x = Some(bounds.origin.x);
                                        window.request_animation_frame();
                                    }
                                },
                                |_, _, _, _| {},
                            )
                            .size_full(),
                        ),
                    )
                    // 弹簧滑动液态胶囊指示器
                    .when_some(indicator_bounds, |el, (pill_left, pill_width)| {
                        el.child(
                            div()
                                .id("top-nav-sliding-pill")
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(pill_left)
                                .w(pill_width)
                                .rounded(LayoutTokens::radius_pill())
                                .bg(tokens.surface_pill_active)
                                .border_1()
                                .border_color(tokens.border_card)
                                .shadow(tokens.shadow_card()),
                        )
                    })
                    .children(self.items.into_iter().enumerate().map(|(idx, item)| {
                        let active = item.active;
                        let hover_bg = if active {
                            gpui_kit::transparent_black()
                        } else {
                            tokens.surface_item_hover
                        };
                        let tab_measure_rc = layout_rc.clone();
                        div()
                            .id(item.id)
                            .relative()
                            .h(px(30.0))
                            .min_w(px(58.0))
                            .px(px(14.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .rounded(LayoutTokens::radius_pill())
                            .when(!has_indicator && active, |el| {
                                el.border_1()
                                    .border_color(tokens.border_card)
                                    .bg(tokens.surface_pill_active)
                            })
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if active {
                                tokens.text_strong
                            } else {
                                tokens.text_secondary
                            })
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg).text_color(tokens.text_strong))
                            .when_some(item.on_click, |el, cb| {
                                el.on_click(move |event, window, cx| cb(event, window, cx))
                            })
                            .child(
                                div().absolute().inset_0().child(
                                    canvas(
                                        move |bounds, window, _cx| {
                                            let mut layout = tab_measure_rc.borrow_mut();
                                            if idx >= layout.tab_rects.len() {
                                                layout.tab_rects.resize(idx + 1, None);
                                            }
                                            let next = (bounds.origin.x, bounds.size.width);
                                            let prev = layout.tab_rects[idx];
                                            let changed = prev.is_none_or(|(px_x, px_w)| {
                                                (px_x - next.0).abs() > px(0.5)
                                                    || (px_w - next.1).abs() > px(0.5)
                                            });
                                            if changed {
                                                if prev.is_some_and(|(_, px_w)| {
                                                    (px_w - next.1).abs() > px(0.5)
                                                }) {
                                                    layout.needs_snap = true;
                                                }
                                                layout.tab_rects[idx] = Some(next);
                                                window.request_animation_frame();
                                            }
                                        },
                                        |_, _, _, _| {},
                                    )
                                    .size_full(),
                                ),
                            )
                            .child(item.label)
                    })),
            )
    }
}

/// 水平子标签栏视觉样式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(dead_code)]
pub(crate) enum SubTabStyle {
    /// 默认底部分割线样式（保持向后兼容）。
    #[default]
    Underline,
    /// 原型风格胶囊分段轨道（`surface_pill_track` 槽底，激活项实心 `accent` + `accent_fg`）。
    PillTrack,
}

/// 水平分段子标签单项（用于实例详情四标签、添加账号模式切换等二级导航）。
#[allow(dead_code)]
pub(crate) struct SubTabItem {
    id: ElementId,
    label: SharedString,
    icon: Option<IconName>,
    badge: Option<SharedString>,
    active: bool,
    on_click: Option<ClickHandler>,
}

#[allow(dead_code)]
impl SubTabItem {
    /// 构造水平子标签项。
    pub(crate) fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            badge: None,
            active: false,
            on_click: None,
        }
    }

    /// 附加文字左侧可选的 `14px` 图标。
    pub(crate) fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// 附加可选的轻量计数胶囊。
    pub(crate) fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// 设置激活状态。
    pub(crate) fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// 绑定点击回调。
    pub(crate) fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

/// 水平分段子标签栏。
#[derive(IntoElement)]
#[allow(dead_code)]
pub(crate) struct SubTabBar {
    items: Vec<SubTabItem>,
    style: SubTabStyle,
    equal_width: bool,
}

#[allow(dead_code)]
impl SubTabBar {
    /// 构造子标签栏（默认 `SubTabStyle::Underline` 样式）。
    pub(crate) fn new(items: Vec<SubTabItem>) -> Self {
        Self {
            items,
            style: SubTabStyle::Underline,
            equal_width: false,
        }
    }

    /// 设置子标签栏视觉样式。
    pub(crate) fn style(mut self, style: SubTabStyle) -> Self {
        self.style = style;
        self
    }

    /// 快捷切换为胶囊分段轨道样式（`SubTabStyle::PillTrack`）。
    pub(crate) fn pill_track(mut self) -> Self {
        self.style = SubTabStyle::PillTrack;
        self
    }

    /// 设置是否均分宽度（适用于三等分模式切换等场景）。
    pub(crate) fn equal_width(mut self, equal_width: bool) -> Self {
        self.equal_width = equal_width;
        self
    }
}

impl RenderOnce for SubTabBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        let group_key = self
            .items
            .first()
            .map(|item| format!("subtab-{:?}", item.id))
            .unwrap_or_else(|| "subtab-empty".to_owned());
        match self.style {
            SubTabStyle::Underline => {
                render_underline_tabs(self.items, self.equal_width, &group_key, tokens, window, cx)
                    .into_any_element()
            }
            SubTabStyle::PillTrack => {
                render_pill_track_tabs(self.items, self.equal_width, &group_key, tokens, window, cx)
                    .into_any_element()
            }
        }
    }
}

fn compute_horizontal_spring(
    group_key: &str,
    items_len: usize,
    active_idx: Option<usize>,
    min_width_px: f32,
    window: &mut Window,
    cx: &mut App,
) -> (Rc<RefCell<TopNavLayout>>, Option<(Pixels, Pixels)>) {
    let layout_key: SharedString = format!("{group_key}-layout").into();
    let layout_state = window.use_keyed_state(layout_key, cx, |_, _| {
        Rc::new(RefCell::new(TopNavLayout::default()))
    });
    let layout_rc = layout_state.read(cx).clone();

    let (target_rect, moving_right, needs_snap) = {
        let mut layout = layout_rc.borrow_mut();
        if layout.tab_rects.len() != items_len {
            layout.tab_rects.resize(items_len, None);
        }
        let rect = active_idx
            .and_then(|idx| layout.tab_rects.get(idx).copied().flatten())
            .and_then(|(x, w)| layout.track_origin_x.map(|ox| (x - ox, w)));
        if let Some((new_left, _)) = rect {
            if let Some((old_left, _)) = layout.last_target
                && (new_left - old_left).abs() > px(0.5)
            {
                layout.moving_right = new_left > old_left;
            }
            layout.last_target = rect;
        }
        if active_idx != layout.last_active_idx {
            layout.last_active_idx = active_idx;
        }
        let snap = std::mem::take(&mut layout.needs_snap);
        (rect, layout.moving_right, snap)
    };

    let (left_spring, right_spring) = if needs_snap {
        (Spring::new(Duration::ZERO), Spring::new(Duration::ZERO))
    } else {
        let leading_spring = Spring::new(Duration::from_millis(230)).with_damping(0.72);
        let trailing_spring = Spring::new(Duration::from_millis(360)).with_damping(0.80);
        if moving_right {
            (trailing_spring, leading_spring)
        } else {
            (leading_spring, trailing_spring)
        }
    };

    let left_id: SharedString = format!("{group_key}-left").into();
    let right_id: SharedString = format!("{group_key}-right").into();
    let indicator = target_rect.map(|(to_left, to_width)| {
        let to_right = to_left + to_width;
        let anim_left = spring(left_id, to_left, left_spring, window, cx);
        let anim_right = spring(right_id, to_right, right_spring, window, cx);
        let pill_left = anim_left.min(anim_right - px(min_width_px));
        let pill_width = (anim_right - pill_left).max(px(min_width_px));
        (pill_left, pill_width)
    });

    (layout_rc, indicator)
}

fn render_underline_tabs(
    items: Vec<SubTabItem>,
    equal_width: bool,
    group_key: &str,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let active_idx = items.iter().position(|item| item.active);
    let (layout_rc, indicator_bounds) =
        compute_horizontal_spring(group_key, items.len(), active_idx, 20.0, window, cx);
    let has_indicator = indicator_bounds.is_some();
    let track_measure_rc = layout_rc.clone();

    div()
        .relative()
        .when(equal_width, |el| el.w_full())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .border_b_1()
        .border_color(tokens.border_subtle)
        .pb(px(8.0))
        .child(
            div().absolute().inset_0().child(
                canvas(
                    move |bounds, window, _cx| {
                        let mut layout = track_measure_rc.borrow_mut();
                        let changed = layout
                            .track_origin_x
                            .is_none_or(|prev| (prev - bounds.origin.x).abs() > px(0.5));
                        if changed {
                            layout.track_origin_x = Some(bounds.origin.x);
                            window.request_animation_frame();
                        }
                    },
                    |_, _, _, _| {},
                )
                .size_full(),
            ),
        )
        .when_some(indicator_bounds, |el, (left, width)| {
            el.child(
                div()
                    .absolute()
                    .bottom(px(-1.0))
                    .left(left)
                    .w(width)
                    .h(px(2.0))
                    .rounded(LayoutTokens::radius_pill())
                    .bg(tokens.accent),
            )
        })
        .children(items.into_iter().enumerate().map(|(idx, item)| {
            let active = item.active;
            let text_color = if active {
                tokens.text_strong
            } else {
                tokens.text_secondary
            };
            let tab_measure_rc = layout_rc.clone();
            div()
                .id(item.id)
                .relative()
                .when(equal_width, |el| el.flex_1().justify_center())
                .h(px(32.0))
                .px(px(12.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .rounded(LayoutTokens::radius_sm())
                .when(!has_indicator && active, |el| {
                    el.border_1().border_color(tokens.accent)
                })
                .bg(if active {
                    tokens.accent_soft
                } else {
                    gpui_kit::transparent_black()
                })
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(text_color)
                .cursor_pointer()
                .hover(move |s| {
                    s.bg(if active {
                        tokens.accent_soft
                    } else {
                        tokens.surface_item_hover
                    })
                    .text_color(tokens.text_strong)
                })
                .when_some(item.on_click, |el, cb| {
                    el.on_click(move |event, window, cx| cb(event, window, cx))
                })
                .child(
                    div().absolute().inset_0().child(
                        canvas(
                            move |bounds, window, _cx| {
                                let mut layout = tab_measure_rc.borrow_mut();
                                if idx >= layout.tab_rects.len() {
                                    layout.tab_rects.resize(idx + 1, None);
                                }
                                let next = (bounds.origin.x, bounds.size.width);
                                let prev = layout.tab_rects[idx];
                                let changed = prev.is_none_or(|(px_x, px_w)| {
                                    (px_x - next.0).abs() > px(0.5)
                                        || (px_w - next.1).abs() > px(0.5)
                                });
                                if changed {
                                    if prev.is_some_and(|(_, px_w)| {
                                        (px_w - next.1).abs() > px(0.5)
                                    }) {
                                        layout.needs_snap = true;
                                    }
                                    layout.tab_rects[idx] = Some(next);
                                    window.request_animation_frame();
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .size_full(),
                    ),
                )
                .when_some(item.icon, |el, icon| {
                    el.child(Icon::new(icon).size(px(14.0)).text_color(text_color))
                })
                .child(item.label)
                .when_some(item.badge, |el, badge| {
                    el.child(
                        div()
                            .px(px(7.0))
                            .py(px(1.0))
                            .rounded(LayoutTokens::radius_pill())
                            .bg(tokens.accent_soft)
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.accent)
                            .child(badge),
                    )
                })
        }))
}

fn render_pill_track_tabs(
    items: Vec<SubTabItem>,
    equal_width: bool,
    group_key: &str,
    tokens: ThemeTokens,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let active_idx = items.iter().position(|item| item.active);
    let (layout_rc, indicator_bounds) =
        compute_horizontal_spring(group_key, items.len(), active_idx, 24.0, window, cx);
    let has_indicator = indicator_bounds.is_some();
    let track_measure_rc = layout_rc.clone();

    div()
        .when(equal_width, |el| el.w_full())
        .p(px(3.0))
        .rounded(LayoutTokens::radius_sm())
        .bg(tokens.surface_pill_track)
        .border_1()
        .border_color(tokens.border_subtle)
        .child(
            div()
                .relative()
                .when(equal_width, |el| el.w_full())
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(
                    div().absolute().inset_0().child(
                        canvas(
                            move |bounds, window, _cx| {
                                let mut layout = track_measure_rc.borrow_mut();
                                let changed = layout
                                    .track_origin_x
                                    .is_none_or(|prev| (prev - bounds.origin.x).abs() > px(0.5));
                                if changed {
                                    layout.track_origin_x = Some(bounds.origin.x);
                                    window.request_animation_frame();
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .size_full(),
                    ),
                )
                .when_some(indicator_bounds, |el, (left, width)| {
                    el.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(left)
                            .w(width)
                            .rounded(LayoutTokens::radius_xs())
                            .bg(tokens.accent),
                    )
                })
                .children(items.into_iter().enumerate().map(|(idx, item)| {
                    let active = item.active;
                    let text_color = if active {
                        tokens.accent_fg
                    } else {
                        tokens.text_secondary
                    };
                    let tab_measure_rc = layout_rc.clone();
                    div()
                        .id(item.id)
                        .relative()
                        .when(equal_width, |el| el.flex_1().justify_center())
                        .h(px(30.0))
                        .px(px(12.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .rounded(LayoutTokens::radius_xs())
                        .when(!has_indicator && active, |el| el.bg(tokens.accent))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(text_color)
                        .cursor_pointer()
                        .hover(move |s| {
                            s.bg(if active {
                                gpui_kit::transparent_black()
                            } else {
                                tokens.surface_item_hover
                            })
                            .text_color(if active {
                                tokens.accent_fg
                            } else {
                                tokens.text_strong
                            })
                        })
                        .when_some(item.on_click, |el, cb| {
                            el.on_click(move |event, window, cx| cb(event, window, cx))
                        })
                        .child(
                            div().absolute().inset_0().child(
                                canvas(
                                    move |bounds, window, _cx| {
                                        let mut layout = tab_measure_rc.borrow_mut();
                                        if idx >= layout.tab_rects.len() {
                                            layout.tab_rects.resize(idx + 1, None);
                                        }
                                        let next = (bounds.origin.x, bounds.size.width);
                                        let prev = layout.tab_rects[idx];
                                        let changed = prev.is_none_or(|(px_x, px_w)| {
                                            (px_x - next.0).abs() > px(0.5)
                                                || (px_w - next.1).abs() > px(0.5)
                                        });
                                        if changed {
                                            if prev.is_some_and(|(_, px_w)| {
                                                (px_w - next.1).abs() > px(0.5)
                                            }) {
                                                layout.needs_snap = true;
                                            }
                                            layout.tab_rects[idx] = Some(next);
                                            window.request_animation_frame();
                                        }
                                    },
                                    |_, _, _, _| {},
                                )
                                .size_full(),
                            ),
                        )
                        .when_some(item.icon, |el, icon| {
                            el.child(Icon::new(icon).size(px(14.0)).text_color(text_color))
                        })
                        .child(item.label)
                        .when_some(item.badge, |el, badge| {
                            el.child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(LayoutTokens::radius_pill())
                                    .bg(if active {
                                        tokens.accent_fg.opacity(0.20)
                                    } else {
                                        tokens.accent_soft
                                    })
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if active {
                                        tokens.accent_fg
                                    } else {
                                        tokens.accent
                                    })
                                    .child(badge),
                            )
                        })
                })),
        )
}
