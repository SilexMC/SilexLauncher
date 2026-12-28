//! 顶部与水平导航积木：顶栏分段胶囊轨道（`TopNavTrack`）与水平子标签栏（`SubTabBar`）。
//!
//! 对应原型 `.top-nav-track` 与 `.sub-tab-bar`。

mod pill_track;
mod spring_layout;
mod sub_tab_bar;
mod sub_tab_render;

use std::rc::Rc;

use gpui_kit::{App, ClickEvent, Window};

pub(super) type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub(crate) use pill_track::{PillNavItem, TopNavTrack};
#[allow(unused_imports)]
pub(crate) use sub_tab_bar::{SubTabBar, SubTabItem, SubTabStyle};
