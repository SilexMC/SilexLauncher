//! 下载镜像源抽象与国内镜像（BMCLAPI / MCIM + 官方源自动回退）路由规则。

mod health;
mod provider;
mod rewrite;

pub use crate::net::policy::MirrorPolicy;
pub use provider::{
    DEFAULT_BMCLAPI_BASE, DEFAULT_MCIM_BASE, DefaultMirrorProvider, MirrorProvider, ResourceKind,
};
