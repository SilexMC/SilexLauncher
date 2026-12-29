//! 托管 Java 运行时下载与管理（支持 Mojang 官方源 / BMCLAPI、Adoptium Temurin、Azul Zulu）。

mod adoptium;
mod archive;
mod manager;
mod mojang;
mod scan;
mod zulu;

pub use manager::{
    DownloadableJavaSpec, JavaInstallPhase, JavaInstallProgress, JavaProgressCallback,
    JavaRuntimeSource, ManagedJavaInstallRequest, install_managed_java, managed_runtime_dir,
    recommended_downloadable_javas, resolve_source_order,
};
pub use scan::{
    detect_all_javas, find_java_executable_in_dir, is_managed_runtime_path, remove_managed_runtime,
    scan_managed_runtimes,
};
