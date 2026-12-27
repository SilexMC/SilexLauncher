//! 顶栏账号浮层小菜单与添加账号模态弹窗（无独立账号全屏页）。
//!
//! 1:1 对照冻结原型 `DesignPrototype/src/pages/accounts.ts` 与 `docs/reference/specs/ui-design.md`。

pub(crate) mod modal;
pub(crate) mod popover;
mod switch_view;

pub(crate) use modal::AddAccountModal;
#[allow(unused_imports)]
pub(crate) use popover::format_short_uuid;
pub(crate) use popover::render_account_popover;
