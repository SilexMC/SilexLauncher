//! Modrinth v2 社区生态客户端与强类型数据模型。

pub mod client;
pub mod model;

pub use client::{DEFAULT_MODRINTH_API_BASE, ModrinthClient, ModrinthClientConfig};
pub use model::{
    DependencyType, FileHashes, HashAlgorithmKind, LatestVersionsRequest, ListVersionsQuery,
    ProjectDetail, ProjectGalleryImage, ProjectType, ProjectVersion, SearchHit, SearchQuery,
    SearchResult, SearchSort, VersionDependency, VersionFile, VersionType,
};
