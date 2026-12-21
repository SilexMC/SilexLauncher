//! 版本隔离路径解析、`authlib-injector` JVM 参数构造、启动脱敏与启动契约。

pub mod args;
pub mod authlib;
pub mod isolation;
pub mod sanitizer;

pub use args::{
    DEFAULT_LAUNCHER_NAME, LaunchAuthContext, LaunchCommand, LaunchOptions, build_launch_command,
};
pub use authlib::{
    AUTHLIB_INJECTOR_JAR_FILENAME, AUTHLIB_INJECTOR_LATEST_URL, AuthlibInjectorArtifact,
    AuthlibInjectorChecksums, AuthlibInjectorSpec, PreparedAuthlibInjector,
    ensure_authlib_injector_jar, ensure_authlib_injector_jar_from_url, fetch_latest_artifact,
    fetch_latest_artifact_from_url,
};
pub use isolation::{InstanceIsolationOverride, resolve_game_dir};
pub use sanitizer::{LogSanitizer, REDACTED_PLACEHOLDER};
