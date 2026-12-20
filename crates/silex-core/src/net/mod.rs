//! 网络请求、镜像源路由与下载基础能力。

pub mod client;
pub mod mirror;

pub use client::{
    DEFAULT_CONNECT_TIMEOUT, DEFAULT_READ_TIMEOUT, HttpClientOptions, build_http_client,
    build_http_client_for_proxy, default_user_agent, validate_proxy_url,
};
pub use mirror::{
    DEFAULT_BMCLAPI_BASE, DefaultMirrorProvider, MirrorPolicy, MirrorProvider, ResourceKind,
};
