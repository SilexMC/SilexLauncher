//! Minecraft 单版本元数据（`<version>.json`）强类型模型、继承链拍平与镜像拉取。

mod inherit;
mod model;

pub use inherit::{
    MAX_INHERITANCE_DEPTH, merge_version_metadata, resolve_version_metadata,
    resolve_version_with_loader,
};
pub use model::{
    ArgumentEntry, ArgumentValue, AssetIndexInfo, DEFAULT_LEGACY_JAVA_MAJOR_VERSION,
    DownloadArtifact, JavaVersionInfo, Library, LibraryDownloads, LibraryExtract, VersionArguments,
    VersionDownloads, VersionMetadata, fetch_version_metadata,
};
