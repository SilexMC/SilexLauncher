//! Minecraft 单版本元数据（`<version>.json`）强类型模型、继承链拍平与镜像拉取。

mod inherit;
mod language;
mod model;
mod quick_play;

pub use inherit::{
    MAX_INHERITANCE_DEPTH, merge_version_metadata, resolve_version_metadata,
    resolve_version_with_loader,
};
pub use language::{format_minecraft_lang_code, version_uses_legacy_lang_code};
pub use model::{
    ArgumentEntry, ArgumentValue, AssetIndexInfo, DEFAULT_LEGACY_JAVA_MAJOR_VERSION,
    DownloadArtifact, JavaVersionInfo, Library, LibraryDownloads, LibraryExtract, VersionArguments,
    VersionDownloads, VersionMetadata, fetch_version_metadata, fetch_version_metadata_with_cancel,
};
pub use quick_play::version_supports_quick_play;
