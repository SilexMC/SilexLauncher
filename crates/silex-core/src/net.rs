//! Layer 1 共享网络请求、镜像源路由与并发下载引擎域。
//!
//! 仅依赖 [`crate::error`] 与 [`crate::sys`]，严禁反向依赖 `config` 或上层业务域。

pub(crate) mod adaptive;
pub(crate) mod client;
pub(crate) mod downloader;
pub(crate) mod fetch;
pub(crate) mod hash;
pub(crate) mod mirror;
pub(crate) mod policy;
pub(crate) mod stream_guard;

pub use adaptive::{AdaptiveConcurrency, AdaptivePermit};
pub use client::{
    HttpClientOptions, build_http_client, build_http_client_for_proxy, default_user_agent,
    validate_proxy_url,
};
pub use downloader::{
    DownloadOutcome, DownloadProgressEvent, DownloadTask, Downloader, DownloaderConfig,
    ProgressCallback, part_file_path,
};
pub use fetch::{
    DEFAULT_MAX_TEXT_RESPONSE_BYTES, fetch_text_with_mirror, fetch_text_with_mirror_limited,
};
pub use hash::{ExpectedHash, HashAlgorithm, hash_bytes, hash_file, verify_file};
pub use mirror::{DefaultMirrorProvider, MirrorProvider, ResourceKind};
pub use policy::{MirrorPolicy, SourceMirrorMode};
pub use stream_guard::{StallGuard, StallGuardConfig, parse_content_range_start};
