//! 实例内容与 XMCL 式全局资源库状态、动作、维护与版本切换子模块。

pub(crate) mod actions;
pub(crate) mod helpers;
pub(in crate::features::instances) mod icons;
pub(crate) mod maintenance;
pub(in crate::features::instances) mod maintenance_ops;
pub(in crate::features::instances) mod mutate;
pub(crate) mod store;
pub(in crate::features::instances) mod version_switch;

pub(in crate::features::instances) use store::VersionSwitchModalState;
pub(crate) use store::{ResourceFilterKind, ResourcesStoreState};
