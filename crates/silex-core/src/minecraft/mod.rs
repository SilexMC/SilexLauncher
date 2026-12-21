//! Minecraft 原版元数据、规则评估、依赖库与资源清单域。

pub mod manifest;

pub use manifest::{
    LatestVersions, VERSION_MANIFEST_V2_URL, VersionEntry, VersionManifest, VersionType,
    fetch_version_manifest, fetch_version_manifest_from_url, fetch_version_manifest_with_cache,
};
