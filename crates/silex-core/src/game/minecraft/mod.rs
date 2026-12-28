//! Minecraft 原版元数据、规则评估、依赖库与资源清单域。

pub mod assets;
pub mod installer;
pub mod libraries;
pub mod manifest;
pub mod maven;
pub mod natives;
pub mod rules;
pub mod version;

pub use assets::{
    AssetIndex, AssetObject, MOJANG_RESOURCES_BASE_URL, ResolvedAssetObject, asset_index_file_path,
    asset_object_official_url, asset_object_path, build_asset_index_download_task,
};
pub use installer::{
    InstallEvent, InstallOptions, InstallProgressCallback, InstallReport, VanillaInstaller,
};

pub use libraries::{
    LibraryKind, MOJANG_LIBRARIES_BASE_URL, MavenCoordinate, ResolvedLibrary,
    extract_library_download_tasks, resolve_libraries,
};
pub use manifest::{
    LatestVersions, VERSION_MANIFEST_V2_URL, VersionEntry, VersionManifest, VersionType,
    fetch_version_manifest, fetch_version_manifest_from_url,
    fetch_version_manifest_from_url_with_cancel, fetch_version_manifest_with_cache,
    fetch_version_manifest_with_cache_and_cancel, fetch_version_manifest_with_cancel,
};
pub use natives::{
    MAX_NATIVE_ENTRY_BYTES, MAX_NATIVE_TOTAL_BYTES, NativesExtractOptions, NativesExtractReport,
    extract_native_reader, extract_native_reader_with_limits, extract_native_zip, natives_dir,
    prepare_natives, prepare_natives_to_dir,
};
pub use rules::{OsArch, OsName, Rule, RuleAction, RuleContext, RuleOs, evaluate_rules};
pub use version::{
    ArgumentEntry, ArgumentValue, AssetIndexInfo, DEFAULT_LEGACY_JAVA_MAJOR_VERSION,
    DownloadArtifact, JavaVersionInfo, Library, LibraryDownloads, LibraryExtract,
    MAX_INHERITANCE_DEPTH, VersionArguments, VersionDownloads, VersionMetadata,
    fetch_version_metadata, fetch_version_metadata_with_cancel, format_minecraft_lang_code,
    merge_version_metadata, resolve_version_metadata, resolve_version_with_loader,
    version_supports_quick_play, version_uses_legacy_lang_code,
};
