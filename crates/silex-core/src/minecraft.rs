//! Minecraft 原版元数据、规则评估、依赖库与资源清单域。

pub(crate) mod assets;
pub(crate) mod deps;
pub(crate) mod installer;
pub(crate) mod manifest;
pub(crate) mod rules;
pub(crate) mod version;

pub use assets::{
    AssetIndex, AssetObject, ResolvedAssetObject, asset_index_file_path, asset_object_official_url,
    asset_object_path, build_asset_index_download_task,
};
pub use deps::{
    LibraryKind, MavenCoordinate, NativesExtractOptions, NativesExtractReport, ResolvedLibrary,
    extract_library_download_tasks, extract_native_reader, extract_native_reader_with_limits,
    extract_native_zip, natives_dir, prepare_natives, prepare_natives_to_dir, resolve_libraries,
};
pub use installer::{
    InstallEvent, InstallOptions, InstallProgressCallback, InstallReport, VanillaInstaller,
};
pub use manifest::{
    LatestVersions, VersionEntry, VersionManifest, VersionType, fetch_version_manifest,
    fetch_version_manifest_from_url, fetch_version_manifest_from_url_with_cancel,
    fetch_version_manifest_with_cache, fetch_version_manifest_with_cache_and_cancel,
    fetch_version_manifest_with_cancel,
};
pub use rules::{OsArch, OsName, Rule, RuleAction, RuleContext, RuleOs, evaluate_rules};
pub use version::{
    ArgumentEntry, ArgumentValue, AssetIndexInfo, DownloadArtifact, JavaVersionInfo, Library,
    LibraryDownloads, LibraryExtract, MAX_INHERITANCE_DEPTH, VersionArguments, VersionDownloads,
    VersionMetadata, fetch_version_metadata, fetch_version_metadata_with_cancel,
    format_minecraft_lang_code, merge_version_metadata, resolve_version_metadata,
    resolve_version_with_loader, version_supports_quick_play, version_uses_legacy_lang_code,
};
