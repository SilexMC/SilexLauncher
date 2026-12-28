//! 版本隔离路径解析、`authlib-injector` JVM 参数构造、离线皮肤服务与子进程托管。

use std::path::PathBuf;

use crate::config::StorageLayout;

pub mod args;
pub mod authlib;
pub mod offline_skin;
pub mod runner;

pub use crate::config::isolation::{InstanceIsolationOverride, resolve_game_dir};
pub use crate::sys::encoding::decode_log_line;
pub use crate::sys::sanitizer::{LogSanitizer, REDACTED_PLACEHOLDER};
pub use args::{
    DEFAULT_LAUNCHER_NAME, LaunchAuthContext, LaunchCommand, LaunchOptions, build_launch_command,
};
pub use authlib::{
    AUTHLIB_INJECTOR_JAR_FILENAME, AUTHLIB_INJECTOR_LATEST_URL, AUTHLIB_INJECTOR_META_FILENAME,
    AuthlibInjectorArtifact, AuthlibInjectorChecksums, AuthlibInjectorSpec,
    PreparedAuthlibInjector, ensure_authlib_injector_jar, ensure_authlib_injector_jar_from_url,
    fetch_latest_artifact, fetch_latest_artifact_from_url,
    fetch_latest_artifact_from_url_with_cancel, fetch_latest_artifact_with_cancel,
};
pub use offline_skin::{OfflineSkinProfile, OfflineSkinServer};
pub use runner::{
    DEFAULT_LOG_CHANNEL_CAPACITY, GameLogEvent, GameLogLevel, LOG_DRAIN_TIMEOUT, LogStream,
    MAX_LOG_LINE_BYTES, ProcessExitStatus, ProcessHandle, SpawnedGameProcess, infer_log_level,
    spawn_game_process, spawn_instance_process, spawn_managed_instance_process,
    spawn_managed_process,
};

/// 方案 A：恒定返回独立实例仓目录 `<silex_root>/instances/<instance_id>` 作为 `--gameDir`。
pub fn resolve_instance_game_dir(layout: &StorageLayout, instance_id: &str) -> PathBuf {
    layout.instance_dir(instance_id)
}

/// 方案 A：返回独立实例专属原生动态库解压目录 `<silex_root>/instances/<instance_id>/natives`。
pub fn resolve_instance_natives_dir(layout: &StorageLayout, instance_id: &str) -> PathBuf {
    layout.instance_dir(instance_id).join("natives")
}
