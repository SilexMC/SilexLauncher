//! 游戏子进程异步托管、双流并发字节采集与实时脱敏管线。
//!
//! 使用 `tokio::process::Command` 拉起子进程（Windows 下自动附加 `CREATE_NO_WINDOW` 避免黑窗），
//! 并发读取 stdout/stderr 原始字节流，经 UTF-8/GB18030 解码、[`LogSanitizer`] 脱敏与日志级别归类后
//! 通过有界 `mpsc` 通道推送，并提供状态监测与幂等强杀控制。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinHandle;

use crate::error::{CoreError, Result};
use crate::launch::args::LaunchCommand;
use crate::launch::encoding::decode_log_line;
use crate::launch::sanitizer::LogSanitizer;

/// 默认日志事件通道容量。
pub const DEFAULT_LOG_CHANNEL_CAPACITY: usize = 1024;

/// Windows 进程创建标志：禁止为子进程分配或弹出控制台黑窗。
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 子进程日志输出流来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogStream {
    /// 标准输出流（stdout）。
    Stdout,
    /// 标准错误流（stderr）。
    Stderr,
}

/// 推断后的游戏日志严重级别。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameLogLevel {
    /// 常规信息日志。
    Info,
    /// 警告日志。
    Warn,
    /// 错误或致命异常日志。
    Error,
    /// 调试或追踪日志。
    Debug,
    /// 无法识别明确级别的普通输出。
    Unknown,
}

/// 根据输出流来源与单行日志内容推断 [`GameLogLevel`]。
#[must_use]
pub fn infer_log_level(stream: LogStream, line: &str) -> GameLogLevel {
    use GameLogLevel as L;
    const RULES: &[(&[&str], L)] = &[
        (&["/FATAL]", "[FATAL]", "/ERROR]", "[ERROR]"], L::Error),
        (&["/WARN]", "[WARN]", "[WARNING]"], L::Warn),
        (&["/DEBUG]", "[DEBUG]", "/TRACE]", "[TRACE]"], L::Debug),
        (&["/INFO]", "[INFO]"], L::Info),
        (&["FATAL:", "ERROR:", "EXCEPTION", "CAUSED BY:"], L::Error),
        (&["WARN:", "WARNING:"], L::Warn),
        (&["DEBUG:", "TRACE:"], L::Debug),
        (&["INFO:"], L::Info),
    ];

    let upper = line.to_ascii_uppercase();
    for &(patterns, level) in RULES {
        if patterns.iter().any(|p| upper.contains(p)) {
            return level;
        }
    }
    match stream {
        LogStream::Stderr => L::Error,
        LogStream::Stdout => L::Unknown,
    }
}

/// 单条经解码与脱敏后的游戏日志事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameLogEvent {
    /// 日志来源流（stdout / stderr）。
    pub stream: LogStream,
    /// 推断得到的日志级别。
    pub level: GameLogLevel,
    /// 已解码、剥离行尾换行符并完成脱敏的日志正文。
    pub message: String,
}

/// 托管子进程的最终退出状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessExitStatus {
    /// 操作系统返回的退出码（被信号终止或平台未提供时为 `None`）。
    pub exit_code: Option<i32>,
    /// 进程是否正常成功退出（退出码为 0 且未被主动强杀）。
    pub success: bool,
    /// 进程是否由 [`ProcessHandle::kill`] 主动终止。
    pub killed: bool,
}

/// 进程运行状态与强杀控制共享状态。
#[derive(Debug)]
struct ControlState {
    running: AtomicBool,
    kill_requested: AtomicBool,
    kill_notify: Notify,
}

/// 托管子进程的控制句柄，支持查询运行状态、幂等强杀与等待退出。
#[derive(Debug)]
pub struct ProcessHandle {
    pid: Option<u32>,
    control: Arc<ControlState>,
    wait_task: JoinHandle<Result<ProcessExitStatus>>,
}

impl ProcessHandle {
    /// 返回操作系统分配的子进程 PID（若进程启动瞬间已退出则可能为 `None`）。
    #[must_use]
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// 返回托管子进程及日志采流任务是否仍处于运行状态。
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.control.running.load(Ordering::Acquire)
    }

    /// 幂等请求托管任务立即强杀子进程。
    pub async fn kill(&self) -> Result<()> {
        self.control.kill_requested.store(true, Ordering::Release);
        self.control.kill_notify.notify_waiters();
        Ok(())
    }

    /// 等待子进程退出以及全部 stdout/stderr 日志采集任务完成，返回最终退出状态。
    pub async fn wait(self) -> Result<ProcessExitStatus> {
        match self.wait_task.await {
            Ok(result) => result,
            Err(err) if err.is_cancelled() => Err(CoreError::Cancelled),
            Err(err) => Err(io_err(
                Path::new("process"),
                io::Error::other(format!("process supervisor task failed: {err}")),
            )),
        }
    }
}

/// 成功拉起的游戏子进程句柄及其脱敏日志接收端。
#[derive(Debug)]
pub struct SpawnedGameProcess {
    /// 子进程生命周期控制与状态查询句柄。
    pub handle: ProcessHandle,
    /// 实时脱敏后的日志事件接收通道。
    pub logs: mpsc::Receiver<GameLogEvent>,
}

/// 根据已组装的 [`LaunchCommand`] 拉起受托管的 Minecraft 游戏子进程。
pub fn spawn_game_process(
    command: &LaunchCommand,
    log_channel_capacity: usize,
) -> Result<SpawnedGameProcess> {
    spawn_managed_process(
        command.program(),
        command.raw_args(),
        command.working_dir(),
        command.sanitizer().clone(),
        log_channel_capacity,
    )
}

/// 拉起任意受托管子进程并附带 GB18030/UTF-8 容错双流采集与实时脱敏管线。
pub fn spawn_managed_process(
    program: &Path,
    args: &[String],
    working_dir: &Path,
    sanitizer: LogSanitizer,
    log_channel_capacity: usize,
) -> Result<SpawnedGameProcess> {
    fs::create_dir_all(working_dir).map_err(|source| io_err(working_dir, source))?;

    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(working_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd.spawn().map_err(|source| io_err(program, source))?;
    let pid = child.id();
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| io_err(program, io::Error::other("child stdout pipe unavailable")))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| io_err(program, io::Error::other("child stderr pipe unavailable")))?;

    let (tx, rx) = mpsc::channel(log_channel_capacity.max(1));
    let sanitizer = Arc::new(sanitizer);
    let stdout_task = tokio::spawn(pump_log_stream(
        stdout,
        LogStream::Stdout,
        Arc::clone(&sanitizer),
        tx.clone(),
    ));
    let stderr_task = tokio::spawn(pump_log_stream(stderr, LogStream::Stderr, sanitizer, tx));

    let control = Arc::new(ControlState {
        running: AtomicBool::new(true),
        kill_requested: AtomicBool::new(false),
        kill_notify: Notify::new(),
    });
    let wait_task = tokio::spawn(supervise_child(
        child,
        program.to_path_buf(),
        (stdout_task, stderr_task),
        Arc::clone(&control),
    ));

    Ok(SpawnedGameProcess {
        handle: ProcessHandle {
            pid,
            control,
            wait_task,
        },
        logs: rx,
    })
}

/// 托管子进程退出与强杀信号，并在双流日志采集完成后更新运行状态标志。
async fn supervise_child(
    mut child: Child,
    program: PathBuf,
    readers: (JoinHandle<()>, JoinHandle<()>),
    control: Arc<ControlState>,
) -> Result<ProcessExitStatus> {
    let notified = control.kill_notify.notified();
    tokio::pin!(notified);
    notified.as_mut().enable();

    let outcome = if control.kill_requested.load(Ordering::Acquire) {
        let _ = child.kill().await;
        child.wait().await.map(|s| (s, true))
    } else {
        tokio::select! {
            res = child.wait() => res.map(|s| (s, false)),
            () = &mut notified => {
                let _ = child.kill().await;
                child.wait().await.map(|s| (s, true))
            }
        }
    };

    let _ = readers.0.await;
    let _ = readers.1.await;
    control.running.store(false, Ordering::Release);

    let (status, killed) = outcome.map_err(|e| io_err(&program, e))?;
    Ok(ProcessExitStatus {
        exit_code: status.code(),
        success: status.success() && !killed,
        killed,
    })
}

/// 按字节分块读取单个输出流，逐行解码、脱敏并推送至日志事件通道。
async fn pump_log_stream<R: AsyncRead + Unpin>(
    reader: R,
    stream: LogStream,
    sanitizer: Arc<LogSanitizer>,
    tx: mpsc::Sender<GameLogEvent>,
) {
    let mut buf_reader = BufReader::new(reader);
    let mut line_bytes = Vec::new();
    loop {
        line_bytes.clear();
        match buf_reader.read_until(b'\n', &mut line_bytes).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let message = sanitizer.sanitize(&decode_log_line(&line_bytes));
                let level = infer_log_level(stream, &message);
                if tx
                    .send(GameLogEvent {
                        stream,
                        level,
                        message,
                    })
                    .await
                    .is_err()
                {
                    break;
                }
            }
        }
    }
}

/// 构造路径关联的标准 I/O 核心错误。
fn io_err(path: &Path, source: io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infers_minecraft_and_generic_log_levels() {
        assert_eq!(
            infer_log_level(
                LogStream::Stdout,
                "[12:00:00] [main/INFO]: Setting user: Steve"
            ),
            GameLogLevel::Info
        );
        assert_eq!(
            infer_log_level(
                LogStream::Stdout,
                "[12:00:01] [Render thread/WARN]: Missing sound"
            ),
            GameLogLevel::Warn
        );
        assert_eq!(
            infer_log_level(LogStream::Stdout, "[12:00:02] [main/ERROR]: Crash report"),
            GameLogLevel::Error
        );
        assert_eq!(
            infer_log_level(LogStream::Stdout, "[DEBUG] texture atlas stitched"),
            GameLogLevel::Debug
        );
        assert_eq!(
            infer_log_level(LogStream::Stdout, "plain output line"),
            GameLogLevel::Unknown
        );
        assert_eq!(
            infer_log_level(LogStream::Stderr, "plain stderr output"),
            GameLogLevel::Error
        );
    }
}
