//! 3D 皮肤衣柜中央影棚舞台视图（弹性景深轮播队列 + C 位实时 3D 视口 + 触感翻页按钮）。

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
use crate::ui::theme::{LayoutTokens, SilexTheme};
use crate::ui::widgets::motion;

impl WardrobePage {
    /// 渲染中央影棚舞台与带弹簧位移反馈的无限线性轮播队列。
    pub(super) fn render_stage_carousel(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_idx = self.active_index();
        let total = self.library.skins.len();
        let can_prev = active_idx.is_some_and(|idx| idx > 0);
        let can_next = active_idx.is_some_and(|idx| idx + 1 < total);

        // 盔甲聚焦模式统一弹簧进度（0.0 常规轮播 -> 1.0 聚焦试穿，驱动配角退场、主角右移与推镜、工作台滑入）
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
        let panel_w = (viewport_w * 0.28).clamp(296.0, 328.0);
        let side_opacity = (1.0 - focus_t * 2.0).clamp(0.0, 1.0);
        let side_interactive = focus_t <= 0.35;
        let side_push = px(36.0 * focus_t);

        // 切换皮肤时的方向性弹簧位移（向右翻从右侧滑入，向左翻从左侧滑入）
        let (slide_progress, slide_offset) =
            if self.carousel.slide_epoch > 0 && self.carousel.slide_dir != 0 {
                motion::keyed_entrance(
                    "wardrobe-carousel-slide",
                    self.carousel.slide_epoch,
                    motion::EntranceMotion::new(56.0 * (self.carousel.slide_dir as f32), 240),
                    window,
                    cx,
                )
            } else {
                (1.0_f32, px(0.0))
            };
        let hero_lift = px(10.0 * (1.0 - slide_progress));
        // 在对称 flex justify_center 行内，对中心主角施加 ml(panel_w * focus_t)
        // 可令主角几何中心向右精确平移 panel_w * 0.5 * focus_t，严格居中于右侧剩余区域。
        let hero_shift_x = px(panel_w * focus_t) + slide_offset;

        // 仅在宽屏（>= 1220px）下完整展示远侧 ±2 槽位，避免常规窗口下远侧角色被边缘裁切、半露不露
        let show_far_slots = viewport_w >= 1220.0;
        let left_far = show_far_slots.then(|| {
            if side_interactive {
                self.render_offset_slot(active_idx, -2, SlotDepth::Far, "wardrobe-add-l2", cx)
            } else {
                cards::render_empty_spacer(SlotDepth::Far)
            }
        });
        let left_near = if side_interactive {
            self.render_offset_slot(active_idx, -1, SlotDepth::Near, "wardrobe-add-l1", cx)
        } else {
            cards::render_empty_spacer(SlotDepth::Near)
        };
        let right_near = if side_interactive {
            self.render_offset_slot(active_idx, 1, SlotDepth::Near, "wardrobe-add-r1", cx)
        } else {
            cards::render_empty_spacer(SlotDepth::Near)
        };
        let right_far = show_far_slots.then(|| {
            if side_interactive {
                self.render_offset_slot(active_idx, 2, SlotDepth::Far, "wardrobe-add-r2", cx)
            } else {
                cards::render_empty_spacer(SlotDepth::Far)
            }
        });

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
            // 横向景深轮播主行（常规窗口展示 3 个完整槽位，宽屏自动展开 5 槽位，杜绝边缘半露裁切）
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(14.0))
                    // 左侧配角与左翻页箭头（对称外扩退场，聚焦时禁用点击）
                    .child(
                        div()
                            .mr(side_push)
                            .opacity(side_opacity)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(14.0))
                            .when_some(left_far, |row, slot| {
                                row.child(div().ml(slide_offset).child(slot))
                            })
                            .child(div().ml(slide_offset).child(left_near))
                            .child(self.render_nav_arrow(-1, can_prev && side_interactive, cx)),
                    )
                    // C 位实时 3D 主角（聚焦时平滑右移至右侧空域绝对中心并推镜拉近）
                    .child(
                        div()
                            .ml(hero_shift_x)
                            .mt(hero_lift)
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(self.render_hero_center_slot(active_skin, cx)),
                    )
                    // 右侧配角与右翻页箭头（与左侧严格等宽对称）
                    .child(
                        div()
                            .ml(side_push)
                            .opacity(side_opacity)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(14.0))
                            .child(self.render_nav_arrow(1, can_next && side_interactive, cx))
                            .child(div().ml(slide_offset).child(right_near))
                            .when_some(right_far, |row, slot| {
                                row.child(div().ml(slide_offset).child(slot))
                            }),
                    ),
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

    /// 根据相对偏移量 `offset`（-2, -1, +1, +2）渲染配角快照、右侧末尾 `[+]` 剪影或对称空白占位。
    fn render_offset_slot(
        &self,
        active_idx: Option<usize>,
        offset: isize,
        depth: SlotDepth,
        add_slot_id: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(curr) = active_idx else {
            return cards::render_empty_spacer(depth);
        };

        let target = curr as isize + offset;
        let len = self.library.skins.len() as isize;

        if target >= 0 && target < len {
            cards::render_side_skin_slot(
                &self.library.skins[target as usize],
                depth,
                &self.library.preview_paths,
                cx,
            )
        } else if target == len {
            // 仅在队列最右侧尽头自然露出 `[+]` 人形剪影
            cards::render_add_silhouette_slot(depth, add_slot_id, cx)
        } else {
            cards::render_empty_spacer(depth)
        }
    }

    /// 渲染 C 位两侧的 `<` / `>` 切换按钮（支持点按物理回弹、长按两段加速快翻）。
    fn render_nav_arrow(&self, dir: i8, enabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let tokens = SilexTheme::tokens(cx);
        let is_held = self.carousel.nav_hold_dir == Some(dir);
        let is_flashing = self
            .carousel
            .nav_press_flash
            .is_some_and(|(d, until)| d == dir && Instant::now() < until);
        let is_pressed = is_held || is_flashing;

        let id = if dir < 0 {
            "wardrobe-nav-prev"
        } else {
            "wardrobe-nav-next"
        };
        let glyph = if dir < 0 { "‹" } else { "›" };

        let btn_size = if is_pressed { px(36.0) } else { px(42.0) };
        let nudge_x = if is_pressed {
            px(3.0 * (dir as f32))
        } else {
            px(0.0)
        };

        let mut btn = div()
            .id(id)
            .w(btn_size)
            .h(btn_size)
            .ml(nudge_x)
            .rounded(LayoutTokens::radius_card())
            .bg(if is_pressed {
                tokens.accent_soft
            } else {
                tokens.surface_card
            })
            .border_1()
            .border_color(if is_pressed {
                tokens.accent
            } else {
                tokens.border_card
            })
            .when(is_pressed, |el| el.shadow(tokens.shadow_button_glow()))
            .flex()
            .items_center()
            .justify_center()
            .text_size(if is_pressed { px(20.0) } else { px(22.0) })
            .font_weight(FontWeight::MEDIUM)
            .text_color(if is_pressed {
                tokens.accent
            } else if enabled {
                tokens.text_primary
            } else {
                tokens.text_subtle
            });

        if enabled {
            btn = btn
                .cursor_pointer()
                .hover(move |s| {
                    s.bg(tokens.surface_card_hover)
                        .border_color(tokens.accent.opacity(0.65))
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
            btn = btn.opacity(0.28);
        }

        // 外层固定 44×44 容器，防止按压缩放或方向轻推时挤动旁边元素
        div()
            .w(px(44.0))
            .h(px(44.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(btn.child(glyph))
            .into_any_element()
    }
}
