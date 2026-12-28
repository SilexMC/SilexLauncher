//! 3D 皮肤衣柜当前活跃账号摘要读取工具。

use gpui_kit::Context;
use silex_core::auth::{AccountKind, AccountSummary};

use super::WardrobePage;
use crate::features::accounts::AccountStoreGlobal;

/// 读取当前全局活跃账号摘要。
pub(super) fn active_account_summary(cx: &Context<WardrobePage>) -> Option<AccountSummary> {
    let accounts_entity = cx.try_global::<AccountStoreGlobal>()?.store.clone();
    let accounts = accounts_entity.read(cx);
    let active_id = accounts.active_account_id?;
    accounts
        .accounts
        .iter()
        .find(|acc| acc.record_id == active_id)
        .cloned()
}

/// 当前活跃账号是否支持远端同步（正版或外置账号）。
pub(super) fn can_remote_sync(cx: &Context<WardrobePage>) -> bool {
    active_account_summary(cx).is_some_and(|acc| !matches!(acc.kind, AccountKind::Offline))
}

/// 当前是否存在活跃账号（正版、外置与离线账号均可在衣柜中应用皮肤）。
pub(super) fn can_apply_skin(cx: &Context<WardrobePage>) -> bool {
    active_account_summary(cx).is_some()
}
