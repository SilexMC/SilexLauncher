//! 左侧极简窄栏导航积木（`SidebarNav`，固定宽度 `192px`）。
//!
//! 复用于下载中心（`Minecraft` + 社区资源分组）与全局设置页（7 项设置）。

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

use crate::ui::theme::{LayoutTokens, SilexTheme, ThemeTokens};

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 左侧窄栏导航单项。
#[allow(dead_code)]
pub(crate) struct SidebarNavItem {
    id: ElementId,
    label: SharedString,
    icon: Option<IconName>,
    active: bool,
    on_click: Option<ClickHandler>,
}

#[allow(dead_code)]
impl SidebarNavItem {
    /// 构造左侧窄栏导航项。
    pub(crate) fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            active: false,
            on_click: None,
        }
    }

    /// 设置文字左侧可选的 `16px` 图标。
    pub(crate) fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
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

/// 左侧窄栏导航分组（可选小标题 + 多条导航项）。
#[allow(dead_code)]
pub(crate) struct SidebarNavGroup {
    heading: Option<SharedString>,
    items: Vec<SidebarNavItem>,
}

#[allow(dead_code)]
impl SidebarNavGroup {
    /// 构造无标题分组。
    pub(crate) fn unlabelled(items: Vec<SidebarNavItem>) -> Self {
        Self {
            heading: None,
            items,
        }
    }

    /// 构造带小标题的分组（例如下载页的「社区资源」分组）。
    pub(crate) fn labelled(heading: impl Into<SharedString>, items: Vec<SidebarNavItem>) -> Self {
        Self {
            heading: Some(heading.into()),
            items,
        }
    }
}

/// 左侧极简窄栏导航容器（宽 `192px`）。
#[derive(IntoElement)]
#[allow(dead_code)]
pub(crate) struct SidebarNav {
    groups: Vec<SidebarNavGroup>,
}

#[allow(dead_code)]
impl SidebarNav {
    /// 构造左侧窄栏容器。
    pub(crate) fn new(groups: Vec<SidebarNavGroup>) -> Self {
        Self { groups }
    }
}

#[derive(Default)]
struct SidebarLayout {
    origin_y: Option<Pixels>,
    item_rects: Vec<Option<(Pixels, Pixels)>>,
}

impl RenderOnce for SidebarNav {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = SilexTheme::tokens(cx);
        let group_key = self
            .groups
            .first()
            .and_then(|g| g.items.first())
            .map(|i| format!("sidebar-{:?}", i.id))
            .unwrap_or_else(|| "sidebar-empty".to_owned());

        let (total_items, active_idx) = collect_active_index(&self.groups);
        let (layout_rc, indicator_bounds) =
            compute_sidebar_spring(&group_key, total_items, active_idx, window, cx);
        let has_indicator = indicator_bounds.is_some();

        let mut item_cursor = 0usize;
        let rendered_groups: Vec<_> = self
            .groups
            .into_iter()
            .map(|group| {
                render_nav_group(group, &mut item_cursor, has_indicator, &layout_rc, tokens)
            })
            .collect();

        div()
            .w(px(LayoutTokens::SIDEBAR_W))
            .flex_shrink_0()
            .h_full()
            .px(px(12.0))
            .py(px(16.0))
            .border_r_1()
            .border_color(tokens.border_subtle)
            .bg(tokens.bg_header)
            .child(
                div()
                    .relative()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(render_container_origin_probe(layout_rc))
                    .when_some(indicator_bounds, |el, (top, height)| {
                        el.child(render_spring_indicator(top, height, tokens))
                    })
                    .children(rendered_groups),
            )
    }
}

fn collect_active_index(groups: &[SidebarNavGroup]) -> (usize, Option<usize>) {
    let mut flat_idx = 0usize;
    let mut active_idx = None;
    for group in groups {
        for item in &group.items {
            if item.active {
                active_idx = Some(flat_idx);
            }
            flat_idx += 1;
        }
    }
    (flat_idx, active_idx)
}

fn compute_sidebar_spring(
    group_key: &str,
    total_items: usize,
    active_idx: Option<usize>,
    window: &mut Window,
    cx: &mut App,
) -> (Rc<RefCell<SidebarLayout>>, Option<(Pixels, Pixels)>) {
    let layout_key: SharedString = format!("{group_key}-layout").into();
    let layout_state = window.use_keyed_state(layout_key, cx, |_, _| {
        Rc::new(RefCell::new(SidebarLayout::default()))
    });
    let layout_rc = layout_state.read(cx).clone();

    let target_rect = {
        let mut layout = layout_rc.borrow_mut();
        if layout.item_rects.len() != total_items {
            layout.item_rects.resize(total_items, None);
        }
        active_idx
            .and_then(|idx| layout.item_rects.get(idx).copied().flatten())
            .and_then(|(y, h)| layout.origin_y.map(|oy| (y - oy, h)))
    };

    let slide_spring = Spring::new(Duration::from_millis(260)).with_damping(0.78);
    let top_id: SharedString = format!("{group_key}-top").into();
    let height_id: SharedString = format!("{group_key}-height").into();
    let indicator_bounds = target_rect.map(|(to_top, to_height)| {
        let top = spring(top_id, to_top, slide_spring, window, cx);
        let height = spring(height_id, to_height, slide_spring, window, cx);
        (top, height.max(px(0.0)))
    });

    (layout_rc, indicator_bounds)
}

fn render_container_origin_probe(layout_rc: Rc<RefCell<SidebarLayout>>) -> impl IntoElement {
    div().absolute().inset_0().child(
        canvas(
            move |bounds, window, _cx| {
                let mut layout = layout_rc.borrow_mut();
                let changed = layout
                    .origin_y
                    .is_none_or(|prev| (prev - bounds.origin.y).abs() > px(0.5));
                if changed {
                    layout.origin_y = Some(bounds.origin.y);
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .size_full(),
    )
}

/// 渲染垂直弹簧滑动高亮指示条。
fn render_spring_indicator(top: Pixels, height: Pixels, tokens: ThemeTokens) -> impl IntoElement {
    div()
        .absolute()
        .left_0()
        .right_0()
        .top(top)
        .h(height)
        .rounded(LayoutTokens::radius_sm())
        .border_1()
        .border_color(tokens.accent)
        .bg(tokens.accent_soft)
}

fn render_nav_group(
    group: SidebarNavGroup,
    item_cursor: &mut usize,
    has_indicator: bool,
    layout_rc: &Rc<RefCell<SidebarLayout>>,
    tokens: ThemeTokens,
) -> impl IntoElement + use<> {
    let rendered_items: Vec<_> = group
        .items
        .into_iter()
        .map(|item| {
            let idx = *item_cursor;
            *item_cursor += 1;
            render_nav_item(item, idx, has_indicator, layout_rc.clone(), tokens)
        })
        .collect();

    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .when_some(group.heading, |col, heading| {
            col.child(
                div()
                    .px(px(10.0))
                    .pb(px(4.0))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.text_muted)
                    .child(heading),
            )
        })
        .children(rendered_items)
}

fn render_nav_item(
    item: SidebarNavItem,
    idx: usize,
    has_indicator: bool,
    layout_rc: Rc<RefCell<SidebarLayout>>,
    tokens: ThemeTokens,
) -> impl IntoElement {
    let active = item.active;
    let icon_color = if active {
        tokens.accent
    } else {
        tokens.text_secondary
    };

    div()
        .id(item.id)
        .relative()
        .h(px(34.0))
        .px(px(10.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .rounded(LayoutTokens::radius_sm())
        .when(!has_indicator && active, |el| {
            el.border_1()
                .border_color(tokens.accent)
                .bg(tokens.accent_soft)
        })
        .text_size(px(13.0))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(icon_color)
        .cursor_pointer()
        .hover(move |s| {
            s.bg(if active {
                gpui_kit::transparent_black()
            } else {
                tokens.surface_item_hover
            })
            .text_color(if active {
                tokens.accent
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
                        let mut layout = layout_rc.borrow_mut();
                        if idx >= layout.item_rects.len() {
                            layout.item_rects.resize(idx + 1, None);
                        }
                        let next = (bounds.origin.y, bounds.size.height);
                        let changed = layout.item_rects[idx].is_none_or(|(py_y, py_h)| {
                            (py_y - next.0).abs() > px(0.5) || (py_h - next.1).abs() > px(0.5)
                        });
                        if changed {
                            layout.item_rects[idx] = Some(next);
                            window.request_animation_frame();
                        }
                    },
                    |_, _, _, _| {},
                )
                .size_full(),
            ),
        )
        .when_some(item.icon, |el, icon| {
            el.child(Icon::new(icon).size(px(16.0)).text_color(icon_color))
        })
        .child(item.label)
}
