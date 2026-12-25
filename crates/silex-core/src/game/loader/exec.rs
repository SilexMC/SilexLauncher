//! Mod Loader 受控子进程托管与临时工作目录守卫。

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::Command;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, Result};
use crate::game::launch::encoding::decode_log_line;
use crate::game::launch::sanitizer::LogSanitizer;
use crate::game::loader::io_err;

/// 失败时保留的脱敏日志尾部最大行数。
const MAX_TAIL_LOG_LINES: usize = 40;

/// 单行日志采集最大字节上限（4 KiB），防止异常无换行输出耗尽内存。
const MAX_LOG_LINE_BYTES: usize = 4096;

/// Windows 进程创建标志：禁止弹出控制台黑窗。
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 作用域结束时自动清理临时工作目录的 RAII 守卫。
pub(crate) struct TempWorkDirGuard(pub PathBuf);

impl Drop for TempWorkDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// 运行受控 Java 安装子进程（无黑窗、禁 stdin、取消强杀、UTF-8/GB18030 解码与脱敏尾部采集）。
pub(crate) async fn run_monitored_java(
    java_executable: &Path,
    args: &[String],
    working_dir: &Path,
    label: &str,
    sanitizer: &LogSanitizer,
    cancel: &CancellationToken,
) -> Result<()> {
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
        .map_err(|source| io_err(java_executable, source))?;
    let stdout = child.stdout.take().ok_or_else(|| {
        io_err(
            java_executable,
            std::io::Error::other(format!("{label} stdout pipe unavailable")),
        )
    })?;
    let stderr = child.stderr.take().ok_or_else(|| {
        io_err(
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

    let status = tokio::select! {
        () = cancel.cancelled() => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            let _ = out_task.await;
            let _ = err_task.await;
            return Err(CoreError::Cancelled);
        }
        res = child.wait() => res.map_err(|source| io_err(java_executable, source))?,
    };

    let _ = out_task.await;
    let _ = err_task.await;

    if !status.success() {
        let lines = tail_logs.lock().await;
        let detail = lines.iter().cloned().collect::<Vec<_>>().join(" | ");
        return Err(CoreError::ProcessorFailed {
            jar: label.to_owned(),
            exit_code: status.code(),
            detail,
        });
    }

    Ok(())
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
