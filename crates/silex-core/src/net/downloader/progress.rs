//! 下载器进度事件与进度回调辅助工具。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// 默认字节进度事件最小上报间隔。
pub(super) const DEFAULT_PROGRESS_INTERVAL: Duration = Duration::from_millis(50);

/// 下载进度回调函数类型。
pub type ProgressCallback = Arc<dyn Fn(DownloadProgressEvent) + Send + Sync>;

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

/// 安全触发可选进度回调。
pub(super) fn emit_progress(progress: Option<&ProgressCallback>, event: DownloadProgressEvent) {
    if let Some(cb) = progress {
        cb(event);
    }
}
