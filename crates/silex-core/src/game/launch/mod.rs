//! 版本隔离路径解析、`authlib-injector` JVM 参数构造、启动脱敏、日志解码与子进程托管。

pub mod args;
pub mod authlib;
pub mod encoding;
pub mod isolation;
pub mod runner;
pub mod sanitizer;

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
pub use encoding::decode_log_line;
pub use isolation::{
    InstanceIsolationOverride, resolve_game_dir, resolve_instance_game_dir,
    resolve_instance_natives_dir,
};
pub use runner::{
    DEFAULT_LOG_CHANNEL_CAPACITY, GameLogEvent, GameLogLevel, LOG_DRAIN_TIMEOUT, LogStream,
    MAX_LOG_LINE_BYTES, ProcessExitStatus, ProcessHandle, SpawnedGameProcess, infer_log_level,
    spawn_game_process, spawn_instance_process, spawn_managed_instance_process,
    spawn_managed_process,
};
pub use sanitizer::{LogSanitizer, REDACTED_PLACEHOLDER};
