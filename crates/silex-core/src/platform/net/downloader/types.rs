//! 下载器任务模型、配置选项与内部重试错误分类。

use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::StatusCode;
use uuid::Uuid;

use crate::error::CoreError;
pub use crate::platform::net::downloader::progress::{
    DEFAULT_PROGRESS_INTERVAL, DownloadProgressEvent, ProgressCallback,
};
use crate::platform::net::hash::ExpectedHash;
use crate::platform::net::mirror::ResourceKind;

/// 默认最大并发下载任务数。
pub const DEFAULT_MAX_CONCURRENCY: usize = 32;

/// 默认最大重试轮数（总尝试轮数 = 1 + `max_retries`，默认共 3 轮）。
pub const DEFAULT_MAX_RETRIES: usize = 2;

/// 默认指数退避初始等待时长。
pub const DEFAULT_INITIAL_BACKOFF: Duration = Duration::from_millis(200);

/// 默认指数退避最大等待时长。
pub const DEFAULT_MAX_BACKOFF: Duration = Duration::from_secs(5);

/// 下载器运行配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloaderConfig {
    /// 批量下载允许的最大并发连接数（必须 `>= 1`）。
    pub max_concurrency: usize,
    /// 全部候选源均失败后的额外重试轮数。
    pub max_retries: usize,
    /// 指数退避初始间隔。
    pub initial_backoff: Duration,
    /// 指数退避上限间隔。
    pub max_backoff: Duration,
    /// 单文件流式下载进度回调最小节流间隔。
    pub progress_min_interval: Duration,
}

impl Default for DownloaderConfig {
    fn default() -> Self {
        Self {
            max_concurrency: DEFAULT_MAX_CONCURRENCY,
            max_retries: DEFAULT_MAX_RETRIES,
            initial_backoff: DEFAULT_INITIAL_BACKOFF,
            max_backoff: DEFAULT_MAX_BACKOFF,
            progress_min_interval: DEFAULT_PROGRESS_INTERVAL,
        }
    }
}

/// 单文件下载任务描述。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadTask {
    /// 资源类别，供 [`crate::platform::net::MirrorProvider`] 选择精确的域级镜像规则。
    pub kind: ResourceKind,
    /// 官方原始下载地址。
    pub official_url: String,
    /// 本地最终落盘路径。
    pub destination: PathBuf,
    /// 可选的预期文件字节数。
    pub expected_size: Option<u64>,
    /// 可选的预期摘要（SHA-1 或 SHA-256）。
    pub expected_hash: Option<ExpectedHash>,
}

impl DownloadTask {
    /// 构造基础下载任务。
    pub fn new(
        kind: ResourceKind,
        official_url: impl Into<String>,
        destination: impl Into<PathBuf>,
    ) -> Self {
        Self {
            kind,
            official_url: official_url.into(),
            destination: destination.into(),
            expected_size: None,
            expected_hash: None,
        }
    }

    /// 附加预期文件大小。
    pub fn with_size(mut self, size: u64) -> Self {
        self.expected_size = Some(size);
        self
    }

    /// 附加预期完整性摘要。
    pub fn with_hash(mut self, hash: ExpectedHash) -> Self {
        self.expected_hash = Some(hash);
        self
    }
}

/// 单文件下载执行结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadOutcome {
    /// 目标落盘路径。
    pub destination: PathBuf,
    /// 最终文件字节数。
    pub bytes: u64,
    /// 若命中已存在且校验通过的本地文件则为 `true`。
    pub skipped: bool,
    /// 实际成功下载的源 URL；跳过下载时为 `None`。
    pub source_url: Option<String>,
}

/// 生成目标文件对应的唯一 `.part` 临时落盘路径。
pub fn part_file_path(destination: &Path) -> PathBuf {
    let mut os = destination.as_os_str().to_os_string();
    os.push(format!(".{}.part", Uuid::new_v4()));
    PathBuf::from(os)
}

/// 单次候选源尝试失败的内部错误分类。
pub(super) enum AttemptError {
    Cancelled,
    Transport(String),
    HttpStatus {
        status: StatusCode,
        retryable: bool,
    },
    SizeMismatch {
        expected: u64,
        actual: u64,
    },
    HashMismatch {
        expected: String,
        actual: String,
    },
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl AttemptError {
    pub(super) fn is_retryable(&self) -> bool {
        match self {
            Self::Transport(_) | Self::SizeMismatch { .. } | Self::HashMismatch { .. } => true,
            Self::HttpStatus { retryable, .. } => *retryable,
            Self::Cancelled | Self::Io { .. } => false,
        }
    }

    /// 返回该错误是否应上报给镜像健康追踪器，以及是否命中 HTTP 429 限流。
    ///
    /// - 取消与本地 I/O 失败与远端源无关，不上报；
    /// - HTTP 404 仅表示单个文件尚未同步，仍会回退至下一候选源，但不触发整主机熔断。
    pub(super) fn mirror_failure_report(&self) -> Option<bool> {
        match self {
            Self::Cancelled | Self::Io { .. } => None,
            Self::HttpStatus { status, .. } if *status == StatusCode::NOT_FOUND => None,
            Self::HttpStatus { status, .. } => Some(*status == StatusCode::TOO_MANY_REQUESTS),
            Self::Transport(_) | Self::SizeMismatch { .. } | Self::HashMismatch { .. } => {
                Some(false)
            }
        }
    }

    pub(super) fn summary(&self) -> String {
        match self {
            Self::Cancelled => "cancelled".to_owned(),
            Self::Transport(msg) => format!("transport error: {msg}"),
            Self::HttpStatus { status, .. } => format!("http status {status}"),
            Self::SizeMismatch { expected, actual } => {
                format!("size mismatch: expected {expected}, actual {actual}")
            }
            Self::HashMismatch { expected, actual } => {
                format!("checksum mismatch: expected {expected}, actual {actual}")
            }
            Self::Io { path, source } => format!("io error at {}: {source}", path.display()),
        }
    }

    pub(super) fn into_core_error(self, url: String, destination: PathBuf) -> CoreError {
        match self {
            Self::Cancelled => CoreError::Cancelled,
            Self::HashMismatch { expected, actual } => CoreError::HashMismatch {
                path: destination,
                expected,
                actual,
            },
            Self::Io { path, source } => CoreError::Io { path, source },
            other => CoreError::DownloadFailed {
                url,
                path: destination,
                detail: other.summary(),
            },
        }
    }
}

/// 判断 HTTP 状态码是否属于可重试 / 自动回退类别（404 / 408 / 429 / 5xx）。
pub(super) fn is_retryable_status(status: StatusCode) -> bool {
    status == StatusCode::NOT_FOUND
        || status == StatusCode::REQUEST_TIMEOUT
        || status == StatusCode::TOO_MANY_REQUESTS
        || status.is_server_error()
}

/// 计算指定轮次的指数退避等待时长。
pub(super) fn backoff_duration(initial: Duration, max: Duration, round: usize) -> Duration {
    let shift = u32::try_from(round).unwrap_or(u32::MAX).min(16);
    let factor = 1u32.checked_shl(shift).unwrap_or(u32::MAX);
    initial.saturating_mul(factor).min(max)
}

/// 包装路径相关的标准 I/O 错误。
pub(super) fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}
