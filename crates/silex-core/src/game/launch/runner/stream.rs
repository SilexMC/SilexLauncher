//! 游戏子进程日志流类型、级别推断与有界单行采集管线。

use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::sync::mpsc;
use tracing::warn;

use crate::game::launch::encoding::decode_log_line;
use crate::game::launch::sanitizer::LogSanitizer;

/// 单行游戏日志最大缓存字节数（64 KiB），防止超长无换行输出导致内存膨胀。
pub const MAX_LOG_LINE_BYTES: usize = 64 * 1024;

/// 超长单行被截断时追加的提示后缀。
const TRUNCATED_SUFFIX: &str = " ... [truncated]";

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

/// 按有界单行缓冲读取单个输出流，逐行解码、脱敏并推送至日志事件通道。
///
/// 若单行超过 [`MAX_LOG_LINE_BYTES`]，丢弃多余字节直到遇到 `\n` 或 EOF，
/// 并在输出末尾附加截断提示，避免超长无换行日志耗尽内存。
pub(super) async fn pump_log_stream<R: AsyncRead + Unpin>(
    reader: R,
    stream: LogStream,
    sanitizer: Arc<LogSanitizer>,
    tx: mpsc::Sender<GameLogEvent>,
) {
    let mut buf_reader = BufReader::new(reader);
    let mut line_bytes = Vec::new();
    let mut truncated = false;
    let mut has_pending = false;

    loop {
        let chunk = match buf_reader.fill_buf().await {
            Ok([]) => {
                if has_pending {
                    let _ = emit_line(stream, &sanitizer, &tx, &line_bytes, truncated).await;
                }
                break;
            }
            Ok(data) => data,
            Err(err) => {
                warn!(stream = ?stream, error = %err, "读取子进程日志流失败");
                if has_pending {
                    let _ = emit_line(stream, &sanitizer, &tx, &line_bytes, truncated).await;
                }
                break;
            }
        };

        if let Some(nl_pos) = chunk.iter().position(|&b| b == b'\n') {
            append_bounded(&mut line_bytes, &chunk[..nl_pos], &mut truncated);
            buf_reader.consume(nl_pos + 1);
            if !emit_line(stream, &sanitizer, &tx, &line_bytes, truncated).await {
                break;
            }
            line_bytes.clear();
            truncated = false;
            has_pending = false;
        } else {
            let consumed = chunk.len();
            append_bounded(&mut line_bytes, chunk, &mut truncated);
            buf_reader.consume(consumed);
            has_pending = true;
        }
    }
}

/// 将分片追加至单行缓冲，超出 [`MAX_LOG_LINE_BYTES`] 后置位截断标记并丢弃后续字节。
fn append_bounded(line_bytes: &mut Vec<u8>, slice: &[u8], truncated: &mut bool) {
    let remaining = MAX_LOG_LINE_BYTES.saturating_sub(line_bytes.len());
    if slice.len() > remaining {
        *truncated = true;
    }
    if remaining > 0 {
        let take = slice.len().min(remaining);
        line_bytes.extend_from_slice(&slice[..take]);
    }
}

/// 解码、脱敏并推送单条日志事件；接收端已关闭时返回 `false`。
async fn emit_line(
    stream: LogStream,
    sanitizer: &LogSanitizer,
    tx: &mpsc::Sender<GameLogEvent>,
    line_bytes: &[u8],
    truncated: bool,
) -> bool {
    let mut message = sanitizer.sanitize(&decode_log_line(line_bytes));
    if truncated {
        message.push_str(TRUNCATED_SUFFIX);
    }
    let level = infer_log_level(stream, &message);
    tx.send(GameLogEvent {
        stream,
        level,
        message,
    })
    .await
    .is_ok()
}
