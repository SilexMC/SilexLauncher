//! 下载器任务模型、配置选项、进度事件与内部重试辅助工具。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::StatusCode;
use tokio::io::AsyncWriteExt as _;
use tokio_util::sync::CancellationToken;

use crate::error::CoreError;
use crate::net::hash::{ExpectedHash, StreamingHasher};
use crate::net::mirror::ResourceKind;

/// 默认最大并发下载任务数。
pub const DEFAULT_MAX_CONCURRENCY: usize = 32;

/// 默认最大重试轮数（总尝试轮数 = 1 + `max_retries`，默认共 3 轮）。
pub const DEFAULT_MAX_RETRIES: usize = 2;

/// 默认指数退避初始等待时长。
pub const DEFAULT_INITIAL_BACKOFF: Duration = Duration::from_millis(200);

/// 默认指数退避最大等待时长。
pub const DEFAULT_MAX_BACKOFF: Duration = Duration::from_secs(5);

/// 默认字节进度事件最小上报间隔。
pub const DEFAULT_PROGRESS_INTERVAL: Duration = Duration::from_millis(50);

/// 下载进度回调函数类型。
pub type ProgressCallback = Arc<dyn Fn(DownloadProgressEvent) + Send + Sync>;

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
    /// 资源类别，供 [`crate::net::MirrorProvider`] 选择精确的域级镜像规则。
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

/// 下载过程中的结构化进度事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadProgressEvent {
    /// 目标文件已存在且校验通过，直接跳过。
    Skipped {
        /// 目标落盘路径。
        destination: PathBuf,
        /// 已存在文件大小。
        bytes: u64,
    },
    /// 开始向指定候选源发起下载请求。
    Started {
        /// 目标落盘路径。
        destination: PathBuf,
        /// 当前尝试的候选源 URL。
        url: String,
        /// 已知总字节数（优先取任务预期大小，其次取响应头 `Content-Length`）。
        total_bytes: Option<u64>,
    },
    /// 流式写盘过程中的节流进度更新。
    Progress {
        /// 目标落盘路径。
        destination: PathBuf,
        /// 当前已写入字节数。
        downloaded_bytes: u64,
        /// 已知总字节数。
        total_bytes: Option<u64>,
    },
    /// 单次尝试失败，准备切换候选源或退避重试。
    Retrying {
        /// 目标落盘路径。
        destination: PathBuf,
        /// 失败的候选源 URL。
        failed_url: String,
        /// 累计尝试次数（从 1 开始）。
        attempt: usize,
        /// 失败原因诊断摘要。
        reason: String,
    },
    /// 单文件下载并校验原子落盘完成。
    Completed {
        /// 目标落盘路径。
        destination: PathBuf,
        /// 最终文件字节数。
        bytes: u64,
        /// 实际下载成功的源 URL。
        source_url: String,
    },
}

/// 生成目标文件对应的 `.part` 临时落盘路径。
pub fn part_file_path(destination: &Path) -> PathBuf {
    let mut os = destination.as_os_str().to_os_string();
    os.push(".part");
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

/// 安全触发可选进度回调。
pub(super) fn emit_progress(progress: Option<&ProgressCallback>, event: DownloadProgressEvent) {
    if let Some(cb) = progress {
        cb(event);
    }
}

/// 包装路径相关的标准 I/O 错误。
pub(super) fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// 将 HTTP 响应流式写入 `.part` 临时文件并同步计算摘要与节流进度。
pub(super) async fn stream_response_to_part(
    task: &DownloadTask,
    mut response: reqwest::Response,
    part_path: &Path,
    total_bytes: Option<u64>,
    progress_min_interval: Duration,
    cancel: &CancellationToken,
    progress: Option<&ProgressCallback>,
) -> std::result::Result<(u64, Option<String>), AttemptError> {
    if let Some(parent) = task.destination.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|source| AttemptError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
    }

    let mut file = tokio::fs::File::create(part_path)
        .await
        .map_err(|source| AttemptError::Io {
            path: part_path.to_path_buf(),
            source,
        })?;
    let mut hasher = task
        .expected_hash
        .as_ref()
        .map(|expected| StreamingHasher::new(expected.algorithm));
    let mut downloaded_bytes = 0u64;
    let mut last_emit = Instant::now();

    loop {
        let chunk = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(AttemptError::Cancelled),
            next = response.chunk() => {
                next.map_err(|err| AttemptError::Transport(err.to_string()))?
            }
        };
        let Some(bytes) = chunk else {
            break;
        };
        file.write_all(&bytes)
            .await
            .map_err(|source| AttemptError::Io {
                path: part_path.to_path_buf(),
                source,
            })?;
        if let Some(ref mut state) = hasher {
            state.update(&bytes);
        }
        downloaded_bytes = downloaded_bytes.saturating_add(bytes.len() as u64);

        if last_emit.elapsed() >= progress_min_interval {
            emit_progress(
                progress,
                DownloadProgressEvent::Progress {
                    destination: task.destination.clone(),
                    downloaded_bytes,
                    total_bytes,
                },
            );
            last_emit = Instant::now();
        }
    }

    file.flush().await.map_err(|source| AttemptError::Io {
        path: part_path.to_path_buf(),
        source,
    })?;
    file.sync_data().await.map_err(|source| AttemptError::Io {
        path: part_path.to_path_buf(),
        source,
    })?;
    // 显式关闭文件句柄，避免 Windows 下重命名或清理 `.part` 文件时触发占用冲突。
    drop(file);

    Ok((downloaded_bytes, hasher.map(StreamingHasher::finalize_hex)))
}
