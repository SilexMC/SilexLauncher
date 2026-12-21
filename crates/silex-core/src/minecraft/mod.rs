//! Minecraft 原版元数据、规则评估、依赖库与资源清单域。

pub mod libraries;
pub mod manifest;
pub mod rules;
pub mod version;

pub use libraries::{
    LibraryKind, MOJANG_LIBRARIES_BASE_URL, MavenCoordinate, ResolvedLibrary,
    extract_library_download_tasks, resolve_libraries,
};
pub use manifest::{
    LatestVersions, VERSION_MANIFEST_V2_URL, VersionEntry, VersionManifest, VersionType,
    fetch_version_manifest, fetch_version_manifest_from_url, fetch_version_manifest_with_cache,
};
pub use rules::{OsArch, OsName, Rule, RuleAction, RuleContext, RuleOs, evaluate_rules};
pub use version::{
    ArgumentEntry, ArgumentValue, AssetIndexInfo, DEFAULT_LEGACY_JAVA_MAJOR_VERSION,
    DownloadArtifact, JavaVersionInfo, Library, LibraryDownloads, LibraryExtract, VersionArguments,
    VersionDownloads, VersionMetadata, fetch_version_metadata,
};
