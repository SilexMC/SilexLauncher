//! XMCL 式全局内容寻址资源库（CAS）与跨平台硬链接引擎。

mod blobs;
mod hash;
mod index;
mod link;
mod manager;
mod metadata;
mod model;

pub use blobs::BlobStore;
pub use hash::{compute_hashes_from_bytes, compute_hashes_from_file, compute_hashes_from_reader};
pub use index::{ResourceIndex, SCHEMA_VERSION};
pub use link::{
    DISABLED_SUFFIX, is_disabled_path, link_blob_to_target, set_readonly, toggle_disabled,
    unlink_resource,
};
pub use manager::{
    DuplicateInstanceReport, DuplicateInstanceRequest, ExternalLayoutKind, ImportExternalReport,
    ImportExternalRequest, InstanceResourceView, LibraryStorageStats, ResourceManager,
    RollbackReport, SyncInstanceReport,
};
pub use metadata::{
    fallback_display_name, parse_metadata_from_bytes, parse_metadata_from_path,
    parse_metadata_from_path_with_name, parse_metadata_from_reader,
};
pub use model::{
    BlobHashes, BlobSearchQuery, DEFAULT_MAX_SNAPSHOTS_PER_INSTANCE, GcReport, IndexedBlob,
    InstanceResourceRef, InstanceSnapshot, InstanceSnapshotEntry, LinkMode, ResourceKind,
    ResourceMetadata, SnapshotReason, StoredBlob,
};

pub(crate) use link::remove_file_forcing_writable;
pub(crate) use manager::{normalize_rel_path, validate_file_name};
