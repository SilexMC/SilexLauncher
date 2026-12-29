//! 多源并发原子下载器（支持流式 SHA1/SHA256 校验、镜像回退、指数退避与取消清理）。

mod attempt;
mod engine;
mod progress;
mod types;

pub use engine::Downloader;
pub use progress::{DownloadProgressEvent, ProgressCallback};
pub use types::{DownloadOutcome, DownloadTask, DownloaderConfig, part_file_path};
