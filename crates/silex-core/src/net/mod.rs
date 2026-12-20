//! 网络请求、镜像源路由与下载基础能力。

pub mod mirror;

pub use mirror::{
    DEFAULT_BMCLAPI_BASE, DefaultMirrorProvider, MirrorPolicy, MirrorProvider, ResourceKind,
};
