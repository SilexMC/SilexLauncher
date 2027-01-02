//! Modrinth v2 社区生态客户端与强类型数据模型。

mod client;
mod installer;
mod model;

pub use client::{CacheValidators, ConditionalResponse, ModrinthClient, ModrinthClientConfig};
pub(crate) use installer::{
    CandidateDownloadRequest, DownloadRetryPolicy, ExpectedDownload,
    download_candidates_to_temp_verified, short_error_summary,
};
pub use installer::{
    DependencyPlan, InstallTarget, InstalledModrinthItem, ModrinthInstallOptions,
    ModrinthInstallProgress, ModrinthInstallReport, ModrinthInstaller, ResourceUpdateCandidate,
    UpdateDependencyPlan, UpdateDependencyRequirement, UpdatedResourceItem,
};
#[cfg(test)]
pub(crate) use model::LatestVersionsRequest;
pub use model::{
    DependencyType, FileHashes, HashAlgorithmKind, ListVersionsQuery, ProjectDetail,
    ProjectGalleryImage, ProjectType, ProjectVersion, SearchHit, SearchQuery, SearchResult,
    SearchSort, VersionDependency, VersionFile, VersionType, strip_versions_changelog,
};

#[cfg(test)]
#[path = "../tests/unit/modrinth.rs"]
mod tests;
