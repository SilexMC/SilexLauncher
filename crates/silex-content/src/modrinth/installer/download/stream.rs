//! 单次 HTTP 响应流式写盘、低速假死检测、`.part` 清理与全量摘要联合校验。

use std::fs::File;
use std::io::Read as _;
use std::path::Path;
use std::time::Instant;

use sha1::{Digest as _, Sha1};
use sha2::Sha512;
use silex_core::CoreError;
use silex_core::net::{StallGuard, StallGuardConfig};
use tokio::io::AsyncWriteExt as _;
use tokio_util::sync::CancellationToken;

use crate::error::{ContentError, Result};
use crate::modrinth::installer::download::ExpectedDownload;
use crate::store::remove_file_forcing_writable;

/// 断点续传完成后全量校验时的顺序读盘缓冲区大小（64 KiB）。
const VERIFY_READ_BUFFER_BYTES: usize = 64 * 1024;

/// 单次 HTTP 响应流式写盘与低速检测结果。
pub(super) enum StreamBodyOutcome {
    /// 响应体完整写盘并落盘同步。
    Completed {
        written: u64,
        sha1: Option<String>,
        sha512: Option<String>,
    },
    /// 已被外部取消令牌中断。
    Cancelled,
    /// 本地文件系统 I/O 失败。
    LocalIo(ContentError),
    /// 传输中断或触发低速假死（若落盘同步成功则保留 `.part` 与最新偏移量）。
    Interrupted { err: ContentError, next_offset: u64 },
}

/// 断点续传后从头校验 `.part` 的汇总结果。
struct FullFileVerification {
    size: u64,
    sha512: Option<String>,
    sha1: Option<String>,
}

/// 单次流式写盘上下文。
pub(super) struct StreamBodyContext<'a> {
    pub(super) url: &'a str,
    pub(super) temp_path: &'a Path,
    pub(super) initial_offset: u64,
    pub(super) total_size: Option<u64>,
    pub(super) stall_config: StallGuardConfig,
    pub(super) cancel: &'a CancellationToken,
    pub(super) on_progress: Option<&'a (dyn Fn(u64, Option<u64>) + Send + Sync)>,
}

/// 单次流式分块读取结果（区分正常分块、流结束、取消、低速假死与传输错误）。
enum NextChunkResult {
    Chunk(Vec<u8>),
    Eof,
    Cancelled,
    Stalled(u64),
    Transport(reqwest::Error),
}

/// 等待下一块响应数据，同时监听取消令牌与低速假死检测定时器。
async fn read_next_chunk_guarded(
    response: &mut reqwest::Response,
    stall_guard: &mut StallGuard,
    cancel: &CancellationToken,
) -> NextChunkResult {
    loop {
        let next_chunk = if let Some(deadline) = stall_guard.next_check_deadline() {
            tokio::select! {
                biased;
                () = cancel.cancelled() => return NextChunkResult::Cancelled,
                () = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => {
                    let check_now = Instant::now().max(deadline);
                    if let Some(actual_bps) = stall_guard.check_at(check_now) {
                        return NextChunkResult::Stalled(actual_bps);
                    }
                    continue;
                }
                next = response.chunk() => next,
            }
        } else {
            tokio::select! {
                biased;
                () = cancel.cancelled() => return NextChunkResult::Cancelled,
                next = response.chunk() => next,
            }
        };

        return match next_chunk {
            Ok(Some(bytes)) => NextChunkResult::Chunk(bytes.to_vec()),
            Ok(None) => NextChunkResult::Eof,
            Err(err) => NextChunkResult::Transport(err),
        };
    }
}

/// 将 HTTP 响应流式写入 `.part`（支持追加/截断模式），并同步运行 [`StallGuard`] 低速检测。
pub(super) async fn stream_response_body(
    mut response: reqwest::Response,
    ctx: StreamBodyContext<'_>,
) -> StreamBodyOutcome {
    let StreamBodyContext {
        url,
        temp_path,
        initial_offset,
        total_size,
        stall_config,
        cancel,
        on_progress,
    } = ctx;
    let open_res = if initial_offset > 0 {
        tokio::fs::OpenOptions::new()
            .write(true)
            .append(true)
            .open(temp_path)
            .await
    } else {
        tokio::fs::File::create(temp_path).await
    };
    let mut out = match open_res {
        Ok(file) => file,
        Err(source) => {
            return StreamBodyOutcome::LocalIo(ContentError::Io {
                path: temp_path.to_path_buf(),
                source,
            });
        }
    };

    let mut sha1 = (initial_offset == 0).then(Sha1::new);
    let mut sha512 = (initial_offset == 0).then(Sha512::new);
    let mut written = initial_offset;
    let mut stall_guard = StallGuard::new(stall_config);

    loop {
        let chunk = match read_next_chunk_guarded(&mut response, &mut stall_guard, cancel).await {
            NextChunkResult::Chunk(bytes) => bytes,
            NextChunkResult::Eof => break,
            NextChunkResult::Cancelled => {
                drop(out);
                return StreamBodyOutcome::Cancelled;
            }
            NextChunkResult::Stalled(actual_bps) => {
                let next_offset = flush_and_preserve_part(out, temp_path, written).await;
                return StreamBodyOutcome::Interrupted {
                    err: ContentError::ModrinthApi {
                        status: None,
                        url: url.to_owned(),
                        detail: format!("download stalled ({actual_bps} B/s)"),
                    },
                    next_offset,
                };
            }
            NextChunkResult::Transport(err) => {
                let next_offset = flush_and_preserve_part(out, temp_path, written).await;
                return StreamBodyOutcome::Interrupted {
                    err: ContentError::ModrinthApi {
                        status: err.status().map(|s| s.as_u16()),
                        url: url.to_owned(),
                        detail: err.to_string(),
                    },
                    next_offset,
                };
            }
        };

        if let Err(source) = out.write_all(&chunk).await {
            drop(out);
            return StreamBodyOutcome::LocalIo(ContentError::Io {
                path: temp_path.to_path_buf(),
                source,
            });
        }
        if let Some(ref mut hasher) = sha1 {
            hasher.update(&chunk);
        }
        if let Some(ref mut hasher) = sha512 {
            hasher.update(&chunk);
        }
        written = written.saturating_add(chunk.len() as u64);
        if let Some(cb) = on_progress {
            cb(written, total_size);
        }

        if let Some(actual_bps) = stall_guard.record_bytes_at(chunk.len() as u64, Instant::now()) {
            let next_offset = flush_and_preserve_part(out, temp_path, written).await;
            return StreamBodyOutcome::Interrupted {
                err: ContentError::ModrinthApi {
                    status: None,
                    url: url.to_owned(),
                    detail: format!("download stalled ({actual_bps} B/s)"),
                },
                next_offset,
            };
        }
    }

    if let Err(source) = out.flush().await {
        drop(out);
        return StreamBodyOutcome::LocalIo(ContentError::Io {
            path: temp_path.to_path_buf(),
            source,
        });
    }
    if let Err(source) = out.sync_all().await {
        drop(out);
        return StreamBodyOutcome::LocalIo(ContentError::Io {
            path: temp_path.to_path_buf(),
            source,
        });
    }
    drop(out);

    StreamBodyOutcome::Completed {
        written,
        sha1: sha1.map(|h| encode_lower_hex(&h.finalize())),
        sha512: sha512.map(|h| encode_lower_hex(&h.finalize())),
    }
}

/// 传输中断或低速假死时刷盘并关闭 `.part`；成功则返回可续传偏移量，失败则清理 `.part` 并归零。
async fn flush_and_preserve_part(mut out: tokio::fs::File, temp_path: &Path, written: u64) -> u64 {
    let flushed = out.flush().await.is_ok() && out.sync_all().await.is_ok();
    drop(out);
    if flushed {
        written
    } else {
        cleanup_part_file(temp_path).await;
        0
    }
}

/// 校验已写完的 `.part` 完整性：首轮直下用流式摘要，发生断点续传则从头读取全量文件校验。
pub(super) async fn verify_downloaded_part(
    temp_path: &Path,
    initial_offset: u64,
    written: u64,
    stream_sha512: Option<String>,
    stream_sha1: Option<String>,
    expected: ExpectedDownload<'_>,
) -> Result<()> {
    let (actual_size, actual_sha512, actual_sha1) = if initial_offset == 0 {
        (written, stream_sha512, stream_sha1)
    } else {
        let path_owned = temp_path.to_path_buf();
        let need_sha512 = expected.sha512.is_some();
        let need_sha1 = expected.sha1.is_some();
        let full = tokio::task::spawn_blocking(move || {
            verify_part_file_from_start(&path_owned, need_sha512, need_sha1)
        })
        .await
        .map_err(|err| ContentError::InvalidMetadata {
            detail: format!("blocking part verification task failed: {err}"),
        })??;
        (full.size, full.sha512, full.sha1)
    };

    if let Some(exp) = expected.sha512
        && let Some(actual) = actual_sha512
        && !actual.eq_ignore_ascii_case(exp)
    {
        return Err(ContentError::Core(CoreError::HashMismatch {
            path: temp_path.to_path_buf(),
            expected: exp.to_ascii_lowercase(),
            actual,
        }));
    }

    if let Some(exp) = expected.sha1
        && let Some(actual) = actual_sha1
        && !actual.eq_ignore_ascii_case(exp)
    {
        return Err(ContentError::Core(CoreError::HashMismatch {
            path: temp_path.to_path_buf(),
            expected: exp.to_ascii_lowercase(),
            actual,
        }));
    }

    if let Some(exp_size) = expected.size
        && actual_size != exp_size
    {
        return Err(ContentError::InvalidMetadata {
            detail: format!("downloaded size mismatch: expected {exp_size}, actual {actual_size}"),
        });
    }

    Ok(())
}

/// 在阻塞线程池中从头顺序读取完整 `.part` 文件，计算总长度与所需 SHA-512 / SHA-1 摘要。
fn verify_part_file_from_start(
    path: &Path,
    need_sha512: bool,
    need_sha1: bool,
) -> Result<FullFileVerification> {
    let mut file = File::open(path).map_err(|source| ContentError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut buf = vec![0u8; VERIFY_READ_BUFFER_BYTES];
    let mut sha512 = need_sha512.then(Sha512::new);
    let mut sha1 = need_sha1.then(Sha1::new);
    let mut size = 0u64;

    loop {
        let read = file.read(&mut buf).map_err(|source| ContentError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        if read == 0 {
            break;
        }
        let slice = &buf[..read];
        if let Some(ref mut hasher) = sha512 {
            hasher.update(slice);
        }
        if let Some(ref mut hasher) = sha1 {
            hasher.update(slice);
        }
        size = size.saturating_add(read as u64);
    }

    Ok(FullFileVerification {
        size,
        sha512: sha512.map(|h| encode_lower_hex(&h.finalize())),
        sha1: sha1.map(|h| encode_lower_hex(&h.finalize())),
    })
}

/// 在阻塞线程池中彻底清理 `.part` 临时文件。
pub(super) async fn cleanup_part_file(temp_path: &Path) {
    let cleanup_path = temp_path.to_path_buf();
    drop(tokio::task::spawn_blocking(move || remove_file_forcing_writable(&cleanup_path)).await);
}

fn encode_lower_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}
