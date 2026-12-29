//! Layer 1 跨平台 Java 运行时信息模型、版本解析、自动探测与托管运行时安装域。
//!
//! 仅依赖 [`crate::error`] 与 [`crate::net`]，严禁反向依赖 `config` 或上层业务域。

mod detect;
mod model;
mod runtime;
#[cfg(unix)]
mod unix;
mod version;
#[cfg(windows)]
mod windows;

pub use detect::{
    SystemJavaDetector, deduplicate_and_sort, required_java_major_for_version,
    select_java_for_version,
};
pub use model::{JavaArch, JavaDetector, JavaInstallation};
pub use runtime::{
    DownloadableJavaSpec, JavaInstallPhase, JavaInstallProgress, JavaProgressCallback,
    JavaRuntimeSource, ManagedJavaInstallRequest, detect_all_javas, find_java_executable_in_dir,
    install_managed_java, is_managed_runtime_path, managed_runtime_dir,
    recommended_downloadable_javas, remove_managed_runtime, resolve_source_order,
    scan_managed_runtimes,
};
pub use version::{
    DEFAULT_JAVA_INSPECT_TIMEOUT, JavaReleaseInfo, inspect_java_executable,
    inspect_java_executable_with_timeout, parse_java_major_version, parse_java_version_output,
    parse_release_file_content,
};
