//! 多源并发原子下载器（支持流式 SHA1/SHA256 校验、镜像回退、指数退避与取消清理）。

mod attempt;
mod engine;
pub mod progress;
pub mod types;

pub use engine::Downloader;
pub use progress::{DEFAULT_PROGRESS_INTERVAL, DownloadProgressEvent, ProgressCallback};
pub use types::{
    DEFAULT_INITIAL_BACKOFF, DEFAULT_MAX_BACKOFF, DEFAULT_MAX_CONCURRENCY, DEFAULT_MAX_RETRIES,
    DownloadOutcome, DownloadTask, DownloaderConfig, part_file_path,
};
