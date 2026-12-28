//! Layer 1 共享网络请求、镜像源路由与并发下载引擎域。
//!
//! 仅依赖 [`crate::error`] 与 [`crate::sys`]，严禁反向依赖 `config` 或上层业务域。

pub mod client;
pub mod downloader;
pub mod fetch;
pub mod hash;
pub mod mirror;
pub mod policy;

pub use client::{
    DEFAULT_CONNECT_TIMEOUT, DEFAULT_READ_TIMEOUT, HttpClientOptions, build_http_client,
    build_http_client_for_proxy, default_user_agent, redact_proxy_url, validate_proxy_url,
};
pub use downloader::{
    DEFAULT_INITIAL_BACKOFF, DEFAULT_MAX_BACKOFF, DEFAULT_MAX_CONCURRENCY, DEFAULT_MAX_RETRIES,
    DEFAULT_PROGRESS_INTERVAL, DownloadOutcome, DownloadProgressEvent, DownloadTask, Downloader,
    DownloaderConfig, ProgressCallback, part_file_path,
};
pub use fetch::{
    DEFAULT_MAX_TEXT_RESPONSE_BYTES, fetch_text_with_mirror, fetch_text_with_mirror_limited,
};
pub use hash::{ExpectedHash, HashAlgorithm, StreamingHasher, hash_bytes, hash_file, verify_file};
pub use mirror::{
    DEFAULT_BMCLAPI_BASE, DEFAULT_MCIM_BASE, DefaultMirrorProvider, MirrorProvider, ResourceKind,
};
pub use policy::{MirrorPolicy, SourceMirrorMode};
