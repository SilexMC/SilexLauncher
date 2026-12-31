//! 版本隔离路径解析、`authlib-injector` JVM 参数构造、离线皮肤服务与子进程托管。

mod args;
mod authlib;
mod offline_skin;
mod prepare;
mod runner;

// 保留给 `silex-app/tests/integration/features/session.rs` 使用。
pub use crate::sys::sanitizer::LogSanitizer;
pub use args::{
    DEFAULT_LAUNCHER_NAME, LaunchAuthContext, LaunchCommand, LaunchOptions, build_launch_command,
};
pub use authlib::{
    AUTHLIB_INJECTOR_JAR_FILENAME, AUTHLIB_INJECTOR_LATEST_URL, AUTHLIB_INJECTOR_META_FILENAME,
    AuthlibInjectorArtifact, AuthlibInjectorChecksums, AuthlibInjectorRequest, AuthlibInjectorSpec,
    PreparedAuthlibInjector, ensure_authlib_injector_jar, ensure_authlib_injector_jar_from_url,
    fetch_latest_artifact, fetch_latest_artifact_from_url,
    fetch_latest_artifact_from_url_with_cancel, fetch_latest_artifact_with_cancel,
};
pub use offline_skin::{OfflineSkinProfile, OfflineSkinServer};
pub use prepare::{
    apply_game_language, apply_prefer_java_exe, apply_windows_gpu_preference, resolve_java,
    run_pre_launch_command,
};
pub use runner::{
    DEFAULT_LOG_CHANNEL_CAPACITY, GameLogEvent, GameLogLevel, LOG_DRAIN_TIMEOUT, LogStream,
    MAX_LOG_LINE_BYTES, ManagedInstanceTarget, ProcessExitStatus, ProcessHandle,
    SpawnedGameProcess, infer_log_level, spawn_game_process, spawn_instance_process,
    spawn_managed_instance_process, spawn_managed_process,
};
