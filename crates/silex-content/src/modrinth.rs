//! Modrinth v2 社区生态客户端与强类型数据模型。

mod client;
mod installer;
mod model;

pub use client::{
    CacheValidators, ConditionalResponse, DEFAULT_MODRINTH_API_BASE, ModrinthClient,
    ModrinthClientConfig,
};
pub use installer::{
    BatchUpdateReport, DependencyPlan, InstallTarget, InstalledModrinthItem,
    ModrinthInstallOptions, ModrinthInstallProgress, ModrinthInstallReport, ModrinthInstaller,
    ResourceUpdateCandidate, UpdateDependencyPlan, UpdateDependencyRequirement,
    UpdatedResourceItem,
};
pub(crate) use installer::{ExpectedDownload, download_url_to_temp_verified};
pub use model::{
    DependencyType, FileHashes, HashAlgorithmKind, LatestVersionsRequest, ListVersionsQuery,
    ProjectDetail, ProjectGalleryImage, ProjectType, ProjectVersion, SearchHit, SearchQuery,
    SearchResult, SearchSort, VersionDependency, VersionFile, VersionType,
    strip_versions_changelog,
};
