//! Layer 0 跨平台系统底座域。
//!
//! 仅依赖 [`crate::error`] 与外部 crate，严禁反向依赖上层业务域（`platform` / `game` / `auth` / `instance` 等），
//! 为全仓提供原子文件持久化、安全单段标识符校验、物理内存探测与自适应分配、
//! 日志字节流解码及统一凭据脱敏管线。

pub(crate) mod encoding;
pub(crate) mod fs;
pub(crate) mod id;
pub mod memory;
pub mod sanitizer;

pub use encoding::decode_log_line;
#[cfg(unix)]
pub use fs::create_validated_symlink;
pub use fs::{
    TomlLoadResult, TomlParseError, backup_corrupted_file, corrupted_backup_path,
    join_safe_relative_path, load_toml_with_recovery, validate_relative_path,
    validate_symlink_target, write_bytes_atomic, write_text_atomic,
};
pub use id::validate_safe_id;
pub use memory::{
    InstanceMemoryProfile, JAVA_32BIT_MAX_HEAP_MB, MEMORY_STEP_MB, MIN_AUTO_HEAP_MB,
    MemoryRecommendation, SOFT_GC_MAX_HEAP_MB, SystemMemoryInfo, probe_system_memory,
};
pub use sanitizer::{LogSanitizer, REDACTED_PLACEHOLDER};
