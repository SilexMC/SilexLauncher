//! 应用配置、代理、版本隔离策略与跨平台目录布局。

pub mod model;
pub mod paths;
pub mod store;

pub use model::{AppConfig, IsolationPolicy, MirrorPolicy, ProxyConfig};
pub use paths::LauncherPaths;
pub use store::{ConfigLoadOutcome, ConfigLoadStatus, ConfigStore};
