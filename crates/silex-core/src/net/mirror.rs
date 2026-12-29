//! 下载镜像源抽象与国内镜像（BMCLAPI / MCIM + 官方源自动回退）路由规则。

mod health;
mod provider;
mod rewrite;

pub use provider::{DefaultMirrorProvider, MirrorProvider, ResourceKind};
