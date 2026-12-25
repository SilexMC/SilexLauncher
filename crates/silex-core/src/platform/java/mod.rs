//! 跨平台 Java 运行时信息模型、版本解析、自动探测与版本匹配。

pub mod detect;
pub mod model;
#[cfg(unix)]
mod unix;
pub mod version;
#[cfg(windows)]
mod windows;

pub use detect::{
    SystemJavaDetector, deduplicate_and_sort, required_java_major_for_version,
    select_java_for_version,
};
pub use model::{JavaArch, JavaDetector, JavaInstallation};
pub use version::{
    DEFAULT_JAVA_INSPECT_TIMEOUT, JavaReleaseInfo, inspect_java_executable,
    inspect_java_executable_with_timeout, parse_java_major_version, parse_java_version_output,
    parse_release_file_content,
};
