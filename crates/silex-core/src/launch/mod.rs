//! 版本隔离路径解析、`authlib-injector` JVM 参数构造、启动脱敏与启动契约。

pub mod authlib;
pub mod isolation;
pub mod sanitizer;

pub use authlib::AuthlibInjectorSpec;
pub use isolation::{InstanceIsolationOverride, resolve_game_dir};
pub use sanitizer::{LogSanitizer, REDACTED_PLACEHOLDER};
