//! Mod Loader 受控子进程托管与临时工作目录守卫。

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, Result};
use crate::sys::encoding::decode_log_line;
use crate::sys::sanitizer::LogSanitizer;

/// 受控 Java 子进程默认执行超时上限（10 分钟）。
pub(crate) const DEFAULT_JAVA_EXEC_TIMEOUT: Duration = Duration::from_secs(600);

/// 子进程正常退出后等待输出管道排空的超时上限。
const PIPE_DRAIN_TIMEOUT_NORMAL: Duration = Duration::from_secs(5);

/// 子进程被取消或超时强杀后等待输出管道排空的超时上限。
const PIPE_DRAIN_TIMEOUT_ABORTED: Duration = Duration::from_secs(2);

/// 失败时保留的脱敏日志尾部最大行数。
const MAX_TAIL_LOG_LINES: usize = 40;

/// 单行日志采集最大字节上限（4 KiB），防止异常无换行输出耗尽内存。
const MAX_LOG_LINE_BYTES: usize = 4096;

/// Windows 进程创建标志：禁止弹出控制台黑窗。
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 作用域结束时自动清理临时工作目录的 RAII 守卫（在 Tokio 运行时内卸载至阻塞线程池）。
pub(crate) struct TempWorkDirGuard(pub PathBuf);

impl TempWorkDirGuard {
    /// 返回受保护临时工作目录的路径引用。
    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempWorkDirGuard {
    fn drop(&mut self) {
        let path = std::mem::take(&mut self.0);
        if path.as_os_str().is_empty() {
            return;
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn_blocking(move || {
                let _ = fs::remove_dir_all(path);
            });
        } else {
            let _ = fs::remove_dir_all(path);
        }
    }
}

/// 受控 Java 安装子进程的执行参数。
pub(crate) struct MonitoredJavaSpec<'a> {
    pub java_executable: &'a Path,
    pub args: &'a [String],
    pub working_dir: &'a Path,
    pub label: &'a str,
    pub sanitizer: &'a LogSanitizer,
    pub cancel: &'a CancellationToken,
    pub timeout: Duration,
}

/// 运行受控 Java 安装子进程（使用 [`DEFAULT_JAVA_EXEC_TIMEOUT`] 超时上限）。
pub(crate) async fn run_monitored_java(
    java_executable: &Path,
    args: &[String],
    working_dir: &Path,
    label: &str,
    sanitizer: &LogSanitizer,
    cancel: &CancellationToken,
) -> Result<()> {
    run_monitored_java_with_timeout(MonitoredJavaSpec {
        java_executable,
        args,
        working_dir,
        label,
        sanitizer,
        cancel,
        timeout: DEFAULT_JAVA_EXEC_TIMEOUT,
    })
    .await
}

/// 运行受控 Java 安装子进程（无黑窗、禁 stdin、取消/超时强杀、有界排空与脱敏尾部采集）。
pub(crate) async fn run_monitored_java_with_timeout(spec: MonitoredJavaSpec<'_>) -> Result<()> {
    let MonitoredJavaSpec {
        java_executable,
        args,
        working_dir,
        label,
        sanitizer,
        cancel,
        timeout,
    } = spec;
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    let mut cmd = Command::new(java_executable);
    cmd.args(args)
        .current_dir(working_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd
        .spawn()
        .map_err(|source| CoreError::io(java_executable, source))?;
    let stdout = child.stdout.take().ok_or_else(|| {
        CoreError::io(
            java_executable,
            std::io::Error::other(format!("{label} stdout pipe unavailable")),
        )
    })?;
    let stderr = child.stderr.take().ok_or_else(|| {
        CoreError::io(
            java_executable,
            std::io::Error::other(format!("{label} stderr pipe unavailable")),
        )
    })?;

    let tail_logs = Arc::new(Mutex::new(VecDeque::with_capacity(MAX_TAIL_LOG_LINES)));
    let sanitizer_arc = Arc::new(sanitizer.clone());
    let out_task = tokio::spawn(capture_tail(
        stdout,
        Arc::clone(&sanitizer_arc),
        Arc::clone(&tail_logs),
    ));
    let err_task = tokio::spawn(capture_tail(stderr, sanitizer_arc, Arc::clone(&tail_logs)));

    enum WaitOutcome {
        Cancelled,
        TimedOut,
        Exited(std::io::Result<std::process::ExitStatus>),
    }

    let outcome = tokio::select! {
        () = cancel.cancelled() => WaitOutcome::Cancelled,
        () = tokio::time::sleep(timeout) => WaitOutcome::TimedOut,
        res = child.wait() => WaitOutcome::Exited(res),
    };

    match outcome {
        WaitOutcome::Cancelled => {
            kill_and_drain(&mut child, out_task, err_task).await;
            Err(CoreError::Cancelled)
        }
        WaitOutcome::TimedOut => {
            kill_and_drain(&mut child, out_task, err_task).await;
            let tail = collect_tail(&tail_logs).await;
            let detail = if tail.is_empty() {
                format!("timed out after {}ms", timeout.as_millis())
            } else {
                format!("timed out after {}ms: {tail}", timeout.as_millis())
            };
            Err(CoreError::ProcessorFailed {
                jar: label.to_owned(),
                exit_code: None,
                detail,
            })
        }
        WaitOutcome::Exited(res) => {
            let status = match res {
                Ok(status) => status,
                Err(source) => {
                    out_task.abort();
                    err_task.abort();
                    return Err(CoreError::io(java_executable, source));
                }
            };
            tokio::join!(
                drain_task_bounded(out_task, PIPE_DRAIN_TIMEOUT_NORMAL),
                drain_task_bounded(err_task, PIPE_DRAIN_TIMEOUT_NORMAL),
            );
            if !status.success() {
                let detail = collect_tail(&tail_logs).await;
                return Err(CoreError::ProcessorFailed {
                    jar: label.to_owned(),
                    exit_code: status.code(),
                    detail,
                });
            }
            Ok(())
        }
    }
}

async fn kill_and_drain(child: &mut Child, out_task: JoinHandle<()>, err_task: JoinHandle<()>) {
    let _ = child.kill().await;
    let _ = tokio::time::timeout(PIPE_DRAIN_TIMEOUT_ABORTED, child.wait()).await;
    tokio::join!(
        drain_task_bounded(out_task, PIPE_DRAIN_TIMEOUT_ABORTED),
        drain_task_bounded(err_task, PIPE_DRAIN_TIMEOUT_ABORTED),
    );
}

async fn drain_task_bounded(mut handle: JoinHandle<()>, timeout: Duration) {
    if tokio::time::timeout(timeout, &mut handle).await.is_err() {
        handle.abort();
        let _ = handle.await;
    }
}

async fn collect_tail(tail_logs: &Arc<Mutex<VecDeque<String>>>) -> String {
    let lines = tail_logs.lock().await;
    let mut out = String::new();
    for (idx, line) in lines.iter().enumerate() {
        if idx > 0 {
            out.push_str(" | ");
        }
        out.push_str(line);
    }
    out
}

/// 按有界行长读取子进程输出流并经脱敏写入尾部环形队列。
async fn capture_tail<R: AsyncRead + Unpin>(
    reader: R,
    sanitizer: Arc<LogSanitizer>,
    tail: Arc<Mutex<VecDeque<String>>>,
) {
    let mut buf = BufReader::new(reader);
    let mut line_bytes = Vec::new();
    loop {
        line_bytes.clear();
        let mut truncated = false;
        let mut saw_eof = false;
        loop {
            match buf.fill_buf().await {
                Ok([]) => {
                    saw_eof = true;
                    break;
                }
                Ok(available) => {
                    let newline_pos = available.iter().position(|&b| b == b'\n');
                    let to_consume = match newline_pos {
                        Some(pos) => pos + 1,
                        None => available.len(),
                    };
                    if line_bytes.len() < MAX_LOG_LINE_BYTES {
                        let remain = MAX_LOG_LINE_BYTES - line_bytes.len();
                        let take = to_consume.min(remain);
                        line_bytes.extend_from_slice(&available[..take]);
                        if take < to_consume {
                            truncated = true;
                        }
                    } else {
                        truncated = true;
                    }
                    buf.consume(to_consume);
                    if newline_pos.is_some() {
                        break;
                    }
                }
                Err(_) => {
                    saw_eof = true;
                    break;
                }
            }
        }

        if line_bytes.is_empty() && saw_eof {
            break;
        }
        if !line_bytes.is_empty() {
            let mut sanitized = sanitizer.sanitize(&decode_log_line(&line_bytes));
            if truncated {
                sanitized.push_str("...[truncated]");
            }
            let mut guard = tail.lock().await;
            if guard.len() >= MAX_TAIL_LOG_LINES {
                guard.pop_front();
            }
            guard.push_back(sanitized);
        }
        if saw_eof {
            break;
        }
    }
}
