//! 3D 皮肤衣柜中央影棚舞台视图（苹果展厅风五槽位景深队列 + C 位实时 3D 视口 + 轻盈浮层导航）。

use std::time::{Duration, Instant};

use gpui_kit::base::{Spring, spring};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Styled, Window, div, px,
};

use super::WardrobePage;
use super::armor_panel;
use super::cards::{self, SlotDepth};
use crate::ui::theme::SilexTheme;
use crate::ui::widgets::motion;

/// 启用远景 `±2` 槽位的最小舞台内容宽度（保证常规桌面窗口即可完整展示 5 位纵深阵列）。
const FAR_SLOTS_MIN_STAGE_WIDTH: f32 = 860.0;

impl WardrobePage {
    /// 渲染中央影棚舞台与带视差弹簧反馈的五槽位景深轮播队列。
    pub(super) fn render_stage_carousel(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_idx = self.active_index();
        let total = self.library.skins.len();
        let can_prev = active_idx.is_some_and(|idx| idx > 0);
        let can_next = active_idx.is_some_and(|idx| idx + 1 < total);

        // 盔甲聚焦模式统一弹簧进度（0.0 常规展厅 -> 1.0 聚焦试穿，驱动配角外扩退场、主角右移推镜、工作台滑入）
        let focus_t = spring(
            "wardrobe-armor-focus",
            if self.armor.panel_open {
                1.0_f32
            } else {
                0.0_f32
            },
            Spring::new(Duration::from_millis(320)).with_damping(0.88),
            window,
            cx,
        )
        .clamp(0.0, 1.0);
        self.viewport
            .update(cx, |vp, cx| vp.set_focus_zoom(focus_t, cx));

        let viewport_w = f32::from(window.viewport_size().width);
        let stage_w = viewport_w.max(640.0);
        let center_x = stage_w * 0.5;
        let panel_w = (viewport_w * 0.28).clamp(296.0, 328.0);
        let side_opacity = (1.0 - focus_t * 2.0).clamp(0.0, 1.0);
        let side_interactive = focus_t <= 0.35;

        // 切换皮肤时的方向性弹簧位移（远景/近景/主角分层视差滑动，强化空间景深）
        let (slide_progress, slide_offset_px) =
            if self.carousel.slide_epoch > 0 && self.carousel.slide_dir != 0 {
                motion::keyed_entrance(
                    "wardrobe-carousel-slide",
                    self.carousel.slide_epoch,
                    motion::EntranceMotion::new(52.0 * (self.carousel.slide_dir as f32), 240),
                    window,
                    cx,
                )
            } else {
                (1.0_f32, px(0.0))
            };
        let slide_raw = f32::from(slide_offset_px);
        let hero_lift = px(10.0 * (1.0 - slide_progress));
        // 在全宽居中容器内施加 `ml(panel_w * focus_t)`，使主角几何中心精确右移至右侧剩余区域中心。
        let hero_shift_x = px(panel_w * focus_t + slide_raw);

        // 半圆弧投影横向轨道间距（遵循 sin θ 透视压缩：主角->近景 0.246，近景->远景收紧至 0.142，增强两翼向后弯折包裹感）
        let show_far_slots = stage_w >= FAR_SLOTS_MIN_STAGE_WIDTH;
        let near_orbit_x = (stage_w * 0.246).clamp(206.0, 286.0) + 42.0 * focus_t;
        let far_orbit_x = (stage_w * 0.388).clamp(324.0, 440.0) + 64.0 * focus_t;

        let left_far = (show_far_slots && side_interactive)
            .then(|| self.render_offset_slot(active_idx, -2, SlotDepth::Far, "wardrobe-add-l2", cx))
            .flatten();
        let left_near = side_interactive
            .then(|| {
                self.render_offset_slot(active_idx, -1, SlotDepth::Near, "wardrobe-add-l1", cx)
            })
            .flatten();
        let right_near = side_interactive
            .then(|| self.render_offset_slot(active_idx, 1, SlotDepth::Near, "wardrobe-add-r1", cx))
            .flatten();
        let right_far = (show_far_slots && side_interactive)
            .then(|| self.render_offset_slot(active_idx, 2, SlotDepth::Far, "wardrobe-add-r2", cx))
            .flatten();

        let active_skin = active_idx.and_then(|i| self.library.skins.get(i));

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .overflow_hidden()
            // 按由远及近的 Z 序叠放：远景 ±2 -> 近景 ±1 -> C 位主角 -> 边缘轻盈导航按钮
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    // 1. 远景层（±2）：最低透明度、最高地平线抬升、最缓视差滑动
                    .when_some(left_far, |stage, slot| {
                        let x = center_x - far_orbit_x - SlotDepth::Far.slot_width() * 0.5
                            + slide_raw * 0.68;
                        stage.child(render_positioned_side_slot(x, side_opacity, slot))
                    })
                    .when_some(right_far, |stage, slot| {
                        let x = center_x + far_orbit_x - SlotDepth::Far.slot_width() * 0.5
                            + slide_raw * 0.68;
                        stage.child(render_positioned_side_slot(x, side_opacity, slot))
                    })
                    // 2. 近景层（±1）：中等景深缩放与自然地平线抬升
                    .when_some(left_near, |stage, slot| {
                        let x = center_x - near_orbit_x - SlotDepth::Near.slot_width() * 0.5
                            + slide_raw * 0.88;
                        stage.child(render_positioned_side_slot(x, side_opacity, slot))
                    })
                    .when_some(right_near, |stage, slot| {
                        let x = center_x + near_orbit_x - SlotDepth::Near.slot_width() * 0.5
                            + slide_raw * 0.88;
                        stage.child(render_positioned_side_slot(x, side_opacity, slot))
                    })
                    // 3. C 位实时 3D 主角（聚焦时平滑右移至右侧空域绝对中心并推镜拉近）
                    .child(
                        div()
                            .relative()
                            .ml(hero_shift_x)
                            .mt(hero_lift)
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(self.render_hero_center_slot(active_skin, cx)),
                    )
                    // 4. 舞台左右边缘轻盈浮层翻页按钮（不打断角色队列空间连贯性）
                    .when(side_opacity > 0.02 && total > 1, |stage| {
                        stage
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top_0()
                                    .bottom_0()
                                    .opacity(side_opacity)
                                    .flex()
                                    .items_center()
                                    .child(self.render_nav_arrow(
                                        -1,
                                        can_prev && side_interactive,
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .right_0()
                                    .top_0()
                                    .bottom_0()
                                    .opacity(side_opacity)
                                    .flex()
                                    .items_center()
                                    .child(self.render_nav_arrow(
                                        1,
                                        can_next && side_interactive,
                                        cx,
                                    )),
                            )
                    }),
            )
            // 左侧盔甲与纹饰工作台同步滑入层
            .when(focus_t > 0.01, |stage| {
                stage.child(armor_panel::render_armor_workbench_panel(
                    self, panel_w, focus_t, window, cx,
                ))
            })
    }

    /// 渲染中央绝对主角槽位（大尺寸实时 3D 视口，长按快翻过程中同样保持高清实时渲染）。
    fn render_hero_center_slot(
        &self,
        active_skin: Option<&silex_core::skin::SavedSkin>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if active_skin.is_some() {
            div()
                .w(px(410.0))
                .h_full()
                .max_h(px(540.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(self.viewport.clone())
                .into_any_element()
        } else {
            cards::render_add_silhouette_slot(SlotDepth::HeroEmpty, "wardrobe-add-hero", cx)
        }
    }

    /// 根据相对偏移量 `offset`（-2, -1, +1, +2）渲染配角快照或队列最右侧 `[+]` 剪影。
    fn render_offset_slot(
        &self,
        active_idx: Option<usize>,
        offset: isize,
        depth: SlotDepth,
        add_slot_id: &'static str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let curr = active_idx?;
        let target = curr as isize + offset;
        let len = self.library.skins.len() as isize;

        if target >= 0 && target < len {
            Some(cards::render_side_skin_slot(
                &self.library.skins[target as usize],
                depth,
                &self.library.preview_paths,
                cx,
            ))
        } else if target == len {
            // 仅在队列最右侧尽头自然露出 `[+]` 人形剪影
            Some(cards::render_add_silhouette_slot(depth, add_slot_id, cx))
        } else {
            None
        }
    }

    /// 渲染紧贴舞台左右两端的极简竖向长方体翻页按钮（支持点按回弹与长按两段加速快翻）。
    fn render_nav_arrow(&self, dir: i8, enabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let tokens = SilexTheme::tokens(cx);
        let is_held = self.carousel.nav_hold_dir == Some(dir);
        let is_flashing = self
            .carousel
            .nav_press_flash
            .is_some_and(|(d, until)| d == dir && Instant::now() < until);
        let is_pressed = is_held || is_flashing;
        let is_left = dir < 0;

        let id = if is_left {
            "wardrobe-nav-prev"
        } else {
            "wardrobe-nav-next"
        };
        let glyph = if is_left { "‹" } else { "›" };

        let btn_w = if is_pressed { px(30.0) } else { px(32.0) };
        let btn_h = if is_pressed { px(98.0) } else { px(108.0) };
        let glyph_shift = if is_pressed {
            px(3.0 * (dir as f32))
        } else {
            px(0.0)
        };

        let mut btn = div()
            .id(id)
            .w(btn_w)
            .h(btn_h)
            .flex_shrink_0()
            .when(is_left, |el| {
                el.rounded_r(px(14.0))
                    .border_t_1()
                    .border_b_1()
                    .border_r_1()
            })
            .when(!is_left, |el| {
                el.rounded_l(px(14.0))
                    .border_t_1()
                    .border_b_1()
                    .border_l_1()
            })
            .bg(if is_pressed {
                tokens.accent_soft
            } else {
                tokens.surface_card.opacity(0.46)
            })
            .border_color(if is_pressed {
                tokens.accent
            } else {
                tokens.border_subtle.opacity(0.65)
            })
            .when(is_pressed, |el| el.shadow(tokens.shadow_button_glow()))
            .flex()
            .items_center()
            .justify_center()
            .text_size(if is_pressed { px(20.0) } else { px(22.0) })
            .font_weight(FontWeight::LIGHT)
            .text_color(if is_pressed {
                tokens.accent
            } else if enabled {
                tokens.text_secondary
            } else {
                tokens.text_subtle
            });

        if enabled {
            btn = btn
                .cursor_pointer()
                .opacity(if is_pressed { 1.0 } else { 0.72 })
                .hover(move |s| {
                    s.opacity(1.0)
                        .bg(tokens.surface_card_hover.opacity(0.86))
                        .border_color(tokens.border_card)
                        .text_color(tokens.text_strong)
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.start_nav_hold(dir, cx);
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.stop_nav_hold(cx);
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.stop_nav_hold(cx);
                    }),
                );
        } else {
            btn = btn.opacity(0.0);
        }

        btn.child(div().ml(glyph_shift).child(glyph))
            .into_any_element()
    }
}

/// 将侧边景深槽位以绝对坐标定位于舞台垂直居中轨道。
fn render_positioned_side_slot(left_x: f32, opacity: f32, slot: AnyElement) -> AnyElement {
    div()
        .absolute()
        .left(px(left_x))
        .top_0()
        .bottom_0()
        .opacity(opacity)
        .flex()
        .items_center()
        .justify_center()
        .child(slot)
        .into_any_element()
}
