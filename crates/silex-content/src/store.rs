//! XMCL 式全局内容寻址资源库（CAS）与跨平台硬链接引擎。

mod blobs;
mod hash;
mod index;
mod link;
mod manager;
mod metadata;
mod model;

#[cfg(test)]
pub(crate) use blobs::BlobStore;
#[cfg(test)]
pub(crate) use hash::{compute_hashes_from_bytes, compute_hashes_from_file};
pub use index::ResourceIndex;
#[cfg(test)]
pub(crate) use index::SCHEMA_VERSION;
pub(crate) use link::{
    DISABLED_SUFFIX, is_disabled_path, remove_file_forcing_writable, unlink_resource,
};
#[cfg(test)]
pub(crate) use link::{link_blob_to_target, set_readonly, toggle_disabled};
pub use manager::{
    DuplicateInstanceReport, DuplicateInstanceRequest, ExternalLayoutKind, ImportExternalReport,
    ImportExternalRequest, InstanceResourceView, LibraryStorageStats, ResourceManager,
    RollbackReport, SyncInstanceReport,
};
pub(crate) use manager::{normalize_rel_path, validate_file_name};
#[cfg(test)]
pub(crate) use metadata::{fallback_display_name, parse_metadata_from_bytes};
pub use model::{
    BlobHashes, BlobSearchQuery, GcReport, IndexedBlob, InstanceResourceRef, InstanceSnapshot,
    LinkMode, ResourceKind, ResourceMetadata, SnapshotReason,
};

#[cfg(test)]
#[path = "../tests/unit/store.rs"]
mod tests;
