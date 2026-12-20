//! 应用配置、代理、版本隔离策略与跨平台目录布局。

pub mod model;
pub mod paths;

pub use model::{AppConfig, IsolationPolicy, ProxyConfig};
pub use paths::LauncherPaths;
