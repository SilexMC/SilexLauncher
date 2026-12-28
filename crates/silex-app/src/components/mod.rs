//! 零业务耦合的可复用 UI 积木库。
//!
//! 严格对照冻结原型 `DesignPrototype/src/components/` 与 `docs/reference/specs/ui-design.md` 实现，
//! 仅消费 `theme::SilexTheme` 与 `gpui_kit`，严禁在此层直接调用 `silex-core` 或状态实体。

pub(crate) mod card;
pub(crate) mod instance_avatar;
pub(crate) mod modal;
pub(crate) mod motion;
pub(crate) mod pixel_art;
pub(crate) mod progress;
pub(crate) mod sidebar_nav;
pub(crate) mod skin_viewport;
pub(crate) mod status;
pub(crate) mod top_nav;

#[allow(unused_imports)]
pub(crate) use card::SectionCard;
#[allow(unused_imports)]
pub(crate) use instance_avatar::render_instance_avatar;
#[allow(unused_imports)]
pub(crate) use modal::ModalDialog;
#[allow(unused_imports)]
pub(crate) use pixel_art::{PixelAvatar, PixelBlock, PixelBlockKind};
#[allow(unused_imports)]
pub(crate) use progress::{MemoryBar, MemorySegments, ProgressBar, ProgressTone};
#[allow(unused_imports)]
pub(crate) use sidebar_nav::{SidebarNav, SidebarNavGroup, SidebarNavItem};
#[allow(unused_imports)]
pub(crate) use skin_viewport::SkinViewport;
#[allow(unused_imports)]
pub(crate) use status::{EmptyState, InlineHint, StatusBadge, Tone};
#[allow(unused_imports)]
pub(crate) use top_nav::{PillNavItem, SubTabBar, SubTabItem, SubTabStyle, TopNavTrack};
