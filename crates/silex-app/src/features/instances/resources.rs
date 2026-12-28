//! 实例内容与 XMCL 式全局资源库状态、动作、维护与版本切换子模块。

pub(crate) mod actions;
pub(crate) mod helpers;
pub(crate) mod icons;
pub(crate) mod maintenance;
pub(crate) mod maintenance_ops;
pub(crate) mod mutate;
pub(crate) mod store;
pub(crate) mod version_switch;

#[allow(unused_imports)]
pub(crate) use store::{ResourceFilterKind, ResourcesStoreState, VersionSwitchModalState};
