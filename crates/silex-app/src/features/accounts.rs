//! 账号垂直切片：玩家身份、认证登录流、皮肤头像缓存、顶栏浮层菜单与添加账号弹窗。

pub(crate) mod actions;
pub(crate) mod add_modal;
pub(crate) mod login_flows;
pub(crate) mod popover;
pub(crate) mod skin_cache;
pub(crate) mod store;
mod switch_view;

use gpui_kit::{App, AppContext, Entity, Global};

pub(crate) use add_modal::AddAccountModal;
#[allow(unused_imports)]
pub(crate) use popover::format_short_uuid;
pub(crate) use popover::render_account_popover;
pub(crate) use store::{AccountMenuView, AccountStoreState, AddAccountTab, DeviceCodeState};

/// 注册在 GPUI `Global` 中的账号管理状态实体句柄。
pub(crate) struct AccountStoreGlobal {
    pub(crate) store: Entity<AccountStoreState>,
}

impl Global for AccountStoreGlobal {}

impl AccountStoreGlobal {
    /// 初始化全局账号状态实体并注册至 GPUI `Global`。
    pub(crate) fn init(cx: &mut App) {
        let store = cx.new(|_| AccountStoreState::new());
        cx.set_global(Self { store });
    }

    /// 获取共享 `Entity<AccountStoreState>` 克隆。
    pub(crate) fn entity(cx: &App) -> Entity<AccountStoreState> {
        cx.global::<Self>().store.clone()
    }
}
