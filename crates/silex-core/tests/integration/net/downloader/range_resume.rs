//! HTTP `Range` 断点续传、200 降级重写与 416 偏移重置集成测试。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use silex_core::error::{CoreError, Result};
use silex_core::net::{DownloadTask, ExpectedHash, HashAlgorithm, ResourceKind, hash_bytes};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

use super::{TempDirGuard, assert_no_part_files, build_test_downloader, fast_config};

/// 读取一次 HTTP 请求头并提取 `Range` 请求头值（若存在）。
async fn read_range_header(socket: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 512];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 8192 {
        match socket.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let header_text = String::from_utf8_lossy(&buf);
    for line in header_text.lines() {
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("range")
        {
            return Some(value.trim().to_owned());
        }
    }
    None
}

/// 绑定本地临时端口用于模拟 HTTP 断流与 `Range` 响应。
async fn bind_loopback() -> Result<(TcpListener, std::net::SocketAddr)> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|source| CoreError::Io {
            path: PathBuf::from("127.0.0.1:0"),
            source,
        })?;
    let addr = listener.local_addr().map_err(|source| CoreError::Io {
        path: PathBuf::from("127.0.0.1:0"),
        source,
    })?;
    Ok((listener, addr))
}

/// 生成确定性测试二进制载荷。
fn sample_payload(len: usize) -> Vec<u8> {
    (0u8..=255).cycle().take(len).collect()
}

/// 获取记录的 `Range` 请求头快照。
fn snapshot_ranges(ranges: &Arc<Mutex<Vec<Option<String>>>>) -> Result<Vec<Option<String>>> {
    ranges
        .lock()
        .map(|guard| guard.clone())
        .map_err(|_| CoreError::InvalidConfig {
            detail: "recorded ranges mutex poisoned".to_owned(),
        })
}

#[tokio::test]
async fn range_206_resumes_after_mid_stream_disconnect_and_verifies_sha1() -> Result<()> {
    let payload = sample_payload(4096);
    let split = 1536usize;
    let expected_sha1 = hash_bytes(HashAlgorithm::Sha1, &payload);

    let (listener, addr) = bind_loopback().await?;
    let recorded_ranges = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
    let ranges_for_server = Arc::clone(&recorded_ranges);
    let server_payload = payload.clone();

    let server_task = tokio::spawn(async move {
        // 第 1 次请求：声明完整 Content-Length 但仅发送前半部分后断流
        if let Ok((mut socket, _)) = listener.accept().await {
            let range = read_range_header(&mut socket).await;
            if let Ok(mut guard) = ranges_for_server.lock() {
                guard.push(range);
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                server_payload.len()
            );
            drop(socket.write_all(head.as_bytes()).await);
            drop(socket.write_all(&server_payload[..split]).await);
            drop(socket.flush().await);
            drop(socket.shutdown().await);
        }

        // 第 2 次请求：接收 Range 后返回 206 Partial Content 剩余分片
        if let Ok((mut socket, _)) = listener.accept().await {
            let range = read_range_header(&mut socket).await;
            if let Ok(mut guard) = ranges_for_server.lock() {
                guard.push(range);
            }
            let remaining = &server_payload[split..];
            let last_byte = server_payload.len() - 1;
            let head = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {split}-{last_byte}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                server_payload.len(),
                remaining.len()
            );
            drop(socket.write_all(head.as_bytes()).await);
            drop(socket.write_all(remaining).await);
            drop(socket.flush().await);
            drop(socket.shutdown().await);
        }
    });

    let guard = TempDirGuard::new("range-206")?;
    let dest = guard.path().join("resumed.jar");
    let url = format!("http://{addr}/resumed.jar");

    let downloader = build_test_downloader(vec![url.clone()], fast_config(2, 2))?;
    let task = DownloadTask::new(ResourceKind::Library, url.clone(), dest.clone())
        .with_size(payload.len() as u64)
        .with_hash(ExpectedHash::sha1(expected_sha1));

    let outcome = downloader
        .download_file(&task, CancellationToken::new(), None)
        .await?;
    drop(server_task.await);

    assert!(!outcome.skipped);
    assert_eq!(outcome.bytes, payload.len() as u64);
    assert_eq!(outcome.source_url.as_deref(), Some(url.as_str()));
    assert_no_part_files(guard.path())?;

    let disk = tokio::fs::read(&dest)
        .await
        .map_err(|source| CoreError::Io { path: dest, source })?;
    assert_eq!(disk, payload);
    assert_eq!(
        snapshot_ranges(&recorded_ranges)?,
        vec![None, Some(format!("bytes={split}-"))]
    );
    Ok(())
}

#[tokio::test]
async fn range_fallback_to_200_ok_truncates_part_and_succeeds() -> Result<()> {
    let payload = sample_payload(4096);
    let split = 1024usize;
    let expected_sha1 = hash_bytes(HashAlgorithm::Sha1, &payload);

    let (listener, addr) = bind_loopback().await?;
    let recorded_ranges = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
    let ranges_for_server = Arc::clone(&recorded_ranges);
    let server_payload = payload.clone();

    let server_task = tokio::spawn(async move {
        // 第 1 次请求：下发部分数据后断流
        if let Ok((mut socket, _)) = listener.accept().await {
            let range = read_range_header(&mut socket).await;
            if let Ok(mut guard) = ranges_for_server.lock() {
                guard.push(range);
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                server_payload.len()
            );
            drop(socket.write_all(head.as_bytes()).await);
            drop(socket.write_all(&server_payload[..split]).await);
            drop(socket.flush().await);
            drop(socket.shutdown().await);
        }

        // 第 2 次请求：忽略 Range 头，直接返回 200 OK 完整内容
        if let Ok((mut socket, _)) = listener.accept().await {
            let range = read_range_header(&mut socket).await;
            if let Ok(mut guard) = ranges_for_server.lock() {
                guard.push(range);
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                server_payload.len()
            );
            drop(socket.write_all(head.as_bytes()).await);
            drop(socket.write_all(&server_payload).await);
            drop(socket.flush().await);
            drop(socket.shutdown().await);
        }
    });

    let guard = TempDirGuard::new("range-200-fallback")?;
    let dest = guard.path().join("full-rewrite.jar");
    let url = format!("http://{addr}/full-rewrite.jar");

    let downloader = build_test_downloader(vec![url.clone()], fast_config(2, 2))?;
    let task = DownloadTask::new(ResourceKind::Library, url, dest.clone())
        .with_size(payload.len() as u64)
        .with_hash(ExpectedHash::sha1(expected_sha1));

    let outcome = downloader
        .download_file(&task, CancellationToken::new(), None)
        .await?;
    drop(server_task.await);

    assert_eq!(outcome.bytes, payload.len() as u64);
    assert_no_part_files(guard.path())?;

    let disk = tokio::fs::read(&dest)
        .await
        .map_err(|source| CoreError::Io { path: dest, source })?;
    assert_eq!(disk, payload);
    assert_eq!(
        snapshot_ranges(&recorded_ranges)?,
        vec![None, Some(format!("bytes={split}-"))]
    );
    Ok(())
}

#[tokio::test]
async fn range_416_resets_offset_and_redownloads_cleanly() -> Result<()> {
    let payload = sample_payload(4096);
    let split = 2048usize;
    let expected_sha1 = hash_bytes(HashAlgorithm::Sha1, &payload);

    let (listener, addr) = bind_loopback().await?;
    let recorded_ranges = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
    let ranges_for_server = Arc::clone(&recorded_ranges);
    let server_payload = payload.clone();

    let server_task = tokio::spawn(async move {
        // 第 1 次请求：下发一半数据后断流
        if let Ok((mut socket, _)) = listener.accept().await {
            let range = read_range_header(&mut socket).await;
            if let Ok(mut guard) = ranges_for_server.lock() {
                guard.push(range);
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                server_payload.len()
            );
            drop(socket.write_all(head.as_bytes()).await);
            drop(socket.write_all(&server_payload[..split]).await);
            drop(socket.flush().await);
            drop(socket.shutdown().await);
        }

        // 第 2 次请求：收到 Range 后返回 416 Range Not Satisfiable
        if let Ok((mut socket, _)) = listener.accept().await {
            let range = read_range_header(&mut socket).await;
            if let Ok(mut guard) = ranges_for_server.lock() {
                guard.push(range);
            }
            let head = format!(
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                server_payload.len()
            );
            drop(socket.write_all(head.as_bytes()).await);
            drop(socket.flush().await);
            drop(socket.shutdown().await);
        }

        // 第 3 次请求：客户端重置偏移后不带 Range 请求，返回 200 OK 完整载荷
        if let Ok((mut socket, _)) = listener.accept().await {
            let range = read_range_header(&mut socket).await;
            if let Ok(mut guard) = ranges_for_server.lock() {
                guard.push(range);
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                server_payload.len()
            );
            drop(socket.write_all(head.as_bytes()).await);
            drop(socket.write_all(&server_payload).await);
            drop(socket.flush().await);
            drop(socket.shutdown().await);
        }
    });

    let guard = TempDirGuard::new("range-416")?;
    let dest = guard.path().join("reset-416.jar");
    let url = format!("http://{addr}/reset-416.jar");

    let downloader = build_test_downloader(vec![url.clone()], fast_config(2, 2))?;
    let task = DownloadTask::new(ResourceKind::Library, url, dest.clone())
        .with_size(payload.len() as u64)
        .with_hash(ExpectedHash::sha1(expected_sha1));

    let outcome = downloader
        .download_file(&task, CancellationToken::new(), None)
        .await?;
    drop(server_task.await);

    assert_eq!(outcome.bytes, payload.len() as u64);
    assert_no_part_files(guard.path())?;

    let disk = tokio::fs::read(&dest)
        .await
        .map_err(|source| CoreError::Io { path: dest, source })?;
    assert_eq!(disk, payload);
    assert_eq!(
        snapshot_ranges(&recorded_ranges)?,
        vec![None, Some(format!("bytes={split}-")), None]
    );
    Ok(())
}
