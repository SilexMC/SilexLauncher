//! 多源并发 SHA1/SHA256 原子下载器集成测试（基于 `wiremock`）。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use silex_core::config::ProxyConfig;
use silex_core::error::{CoreError, Result};
use silex_core::net::{
    DownloadProgressEvent, DownloadTask, Downloader, DownloaderConfig, ExpectedHash, HashAlgorithm,
    MirrorProvider, ProgressCallback, ResourceKind, build_http_client_for_proxy,
    fetch_text_with_mirror, fetch_text_with_mirror_limited, hash_bytes, part_file_path,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

/// 临时测试目录 RAII 清理守卫。
struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("silex-dl-{prefix}-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).map_err(|source| CoreError::Io {
            path: dir.clone(),
            source,
        })?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 测试用镜像源提供者：按固定前缀列表生成候选 URL（先镜像后官方）。
struct StaticMirrorProvider {
    candidates: Vec<String>,
}

impl MirrorProvider for StaticMirrorProvider {
    fn resolve_candidates(&self, _kind: ResourceKind, official_url: &str) -> Result<Vec<String>> {
        if self.candidates.is_empty() {
            Ok(vec![official_url.to_owned()])
        } else {
            Ok(self.candidates.clone())
        }
    }
}

fn build_test_downloader(candidates: Vec<String>, config: DownloaderConfig) -> Result<Downloader> {
    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let mirror: Arc<dyn MirrorProvider> = Arc::new(StaticMirrorProvider { candidates });
    Downloader::new(client, mirror, config)
}

fn fast_config(max_concurrency: usize, max_retries: usize) -> DownloaderConfig {
    DownloaderConfig {
        max_concurrency,
        max_retries,
        initial_backoff: Duration::from_millis(10),
        max_backoff: Duration::from_millis(50),
        progress_min_interval: Duration::from_millis(1),
    }
}

fn collect_events() -> (Arc<Mutex<Vec<DownloadProgressEvent>>>, ProgressCallback) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    let cb: ProgressCallback = Arc::new(move |event| {
        if let Ok(mut guard) = sink.lock() {
            guard.push(event);
        }
    });
    (events, cb)
}

fn snapshot_events(
    events: &Arc<Mutex<Vec<DownloadProgressEvent>>>,
) -> Result<Vec<DownloadProgressEvent>> {
    events
        .lock()
        .map(|guard| guard.clone())
        .map_err(|_| CoreError::InvalidConfig {
            detail: "events mutex poisoned".to_owned(),
        })
}

/// 递归扫描目录，断言不存在任何 `.part` 临时文件残留。
fn assert_no_part_files(dir: &Path) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir).map_err(|source| CoreError::Io {
        path: dir.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| CoreError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        let entry_path = entry.path();
        if entry_path.is_dir() {
            assert_no_part_files(&entry_path)?;
        } else {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            assert!(!name.ends_with(".part"), "unexpected .part file: {name}");
        }
    }
    Ok(())
}

#[tokio::test]
async fn direct_download_succeeds_with_sha256_and_progress() -> Result<()> {
    let server = MockServer::start().await;
    let payload = b"silex-authlib-injector-payload".to_vec();
    let expected_sha256 = hash_bytes(HashAlgorithm::Sha256, &payload);

    Mock::given(method("GET"))
        .and(path("/artifact/authlib.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(payload.clone()))
        .expect(1)
        .mount(&server)
        .await;

    let guard = TempDirGuard::new("direct")?;
    let dest = guard.path().join("tools").join("authlib.jar");
    let url = format!("{}/artifact/authlib.jar", server.uri());

    let downloader = build_test_downloader(Vec::new(), fast_config(4, 1))?;
    let task = DownloadTask::new(ResourceKind::AuthlibInjector, url.clone(), dest.clone())
        .with_size(payload.len() as u64)
        .with_hash(ExpectedHash::sha256(expected_sha256));

    let (events, cb) = collect_events();
    let outcome = downloader
        .download_file(&task, CancellationToken::new(), Some(cb))
        .await?;

    assert!(!outcome.skipped);
    assert_eq!(outcome.bytes, payload.len() as u64);
    assert_eq!(outcome.source_url.as_deref(), Some(url.as_str()));
    assert_no_part_files(guard.path())?;
    let disk = tokio::fs::read(&dest)
        .await
        .map_err(|source| CoreError::Io { path: dest, source })?;
    assert_eq!(disk, payload);

    let recorded = snapshot_events(&events)?;
    assert!(
        recorded
            .iter()
            .any(|e| matches!(e, DownloadProgressEvent::Started { .. }))
    );
    assert!(
        recorded
            .iter()
            .any(|e| matches!(e, DownloadProgressEvent::Completed { .. }))
    );
    Ok(())
}

#[tokio::test]
async fn mirror_500_falls_back_to_official_and_succeeds() -> Result<()> {
    let mirror_server = MockServer::start().await;
    let official_server = MockServer::start().await;
    let payload = b"official-minecraft-client-jar".to_vec();
    let expected_sha1 = hash_bytes(HashAlgorithm::Sha1, &payload);

    Mock::given(method("GET"))
        .and(path("/v1/client.jar"))
        .respond_with(ResponseTemplate::new(500))
        .expect(1)
        .mount(&mirror_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v1/client.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(payload.clone()))
        .expect(1)
        .mount(&official_server)
        .await;

    let mirror_url = format!("{}/v1/client.jar", mirror_server.uri());
    let official_url = format!("{}/v1/client.jar", official_server.uri());
    let guard = TempDirGuard::new("fallback-500")?;
    let dest = guard.path().join("client.jar");

    let downloader = build_test_downloader(
        vec![mirror_url.clone(), official_url.clone()],
        fast_config(4, 1),
    )?;
    let task = DownloadTask::new(ResourceKind::ClientData, official_url.clone(), dest.clone())
        .with_hash(ExpectedHash::sha1(expected_sha1));

    let (events, cb) = collect_events();
    let outcome = downloader
        .download_file(&task, CancellationToken::new(), Some(cb))
        .await?;

    assert!(!outcome.skipped);
    assert_eq!(outcome.source_url.as_deref(), Some(official_url.as_str()));
    assert_no_part_files(guard.path())?;

    let recorded = snapshot_events(&events)?;
    assert!(recorded.iter().any(|e| matches!(
        e,
        DownloadProgressEvent::Retrying { failed_url, .. } if failed_url == &mirror_url
    )));
    Ok(())
}

#[tokio::test]
async fn sha1_mismatch_falls_back_and_removes_corrupted_part_file() -> Result<()> {
    let mirror_server = MockServer::start().await;
    let official_server = MockServer::start().await;
    let valid_payload = b"authentic-library-jar-content".to_vec();
    let expected_sha1 = hash_bytes(HashAlgorithm::Sha1, &valid_payload);

    Mock::given(method("GET"))
        .and(path("/lib.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"corrupted-mirror-bytes".to_vec()))
        .expect(1)
        .mount(&mirror_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/lib.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(valid_payload.clone()))
        .expect(1)
        .mount(&official_server)
        .await;

    let mirror_url = format!("{}/lib.jar", mirror_server.uri());
    let official_url = format!("{}/lib.jar", official_server.uri());
    let guard = TempDirGuard::new("sha1-fallback")?;
    let dest = guard.path().join("lib.jar");

    let downloader =
        build_test_downloader(vec![mirror_url, official_url.clone()], fast_config(4, 0))?;
    let task = DownloadTask::new(ResourceKind::Library, official_url.clone(), dest.clone())
        .with_hash(ExpectedHash::sha1(expected_sha1.clone()));

    let outcome = downloader
        .download_file(&task, CancellationToken::new(), None)
        .await?;
    assert_eq!(outcome.source_url.as_deref(), Some(official_url.as_str()));
    assert_no_part_files(guard.path())?;

    // 校验所有源均摘要不匹配时返回 HashMismatch 且不残留目标文件或 .part。
    let bad_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/bad.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"always-corrupted".to_vec()))
        .mount(&bad_server)
        .await;

    let bad_url = format!("{}/bad.jar", bad_server.uri());
    let bad_dest = guard.path().join("bad.jar");
    let bad_downloader = build_test_downloader(vec![bad_url.clone()], fast_config(4, 1))?;
    let bad_task = DownloadTask::new(ResourceKind::Library, bad_url, bad_dest.clone())
        .with_hash(ExpectedHash::sha1(expected_sha1));

    let err = bad_downloader
        .download_file(&bad_task, CancellationToken::new(), None)
        .await;
    assert!(matches!(err, Err(CoreError::HashMismatch { .. })));
    assert!(!bad_dest.exists());
    assert_no_part_files(guard.path())?;
    Ok(())
}

#[tokio::test]
async fn existing_verified_file_is_skipped_without_http_request() -> Result<()> {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/objects/aa/asset"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let guard = TempDirGuard::new("skip-verified")?;
    let dest = guard.path().join("asset.dat");
    let payload = b"already-verified-asset-bytes";
    tokio::fs::write(&dest, payload)
        .await
        .map_err(|source| CoreError::Io {
            path: dest.clone(),
            source,
        })?;

    let sha1 = hash_bytes(HashAlgorithm::Sha1, payload);
    let url = format!("{}/objects/aa/asset", server.uri());
    let downloader = build_test_downloader(Vec::new(), fast_config(4, 0))?;
    let task = DownloadTask::new(ResourceKind::AssetObject, url, dest.clone())
        .with_size(payload.len() as u64)
        .with_hash(ExpectedHash::sha1(sha1));

    let (events, cb) = collect_events();
    let outcome = downloader
        .download_file(&task, CancellationToken::new(), Some(cb))
        .await?;

    assert!(outcome.skipped);
    assert_eq!(outcome.bytes, payload.len() as u64);
    assert!(outcome.source_url.is_none());

    let recorded = snapshot_events(&events)?;
    assert_eq!(
        recorded,
        vec![DownloadProgressEvent::Skipped {
            destination: dest,
            bytes: payload.len() as u64,
        }]
    );
    Ok(())
}

/// 统计并发请求峰值的自定义响应器。
struct ConcurrencyTracker {
    in_flight: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
    delay: Duration,
}

impl Respond for ConcurrencyTracker {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let current = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.peak.fetch_max(current, Ordering::SeqCst);
        std::thread::sleep(self.delay);
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        ResponseTemplate::new(200).set_body_string(request.url.path().to_owned())
    }
}

#[tokio::test]
async fn batch_download_respects_max_concurrency_limit() -> Result<()> {
    let server = MockServer::start().await;
    let in_flight = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));

    let tracker = ConcurrencyTracker {
        in_flight: Arc::clone(&in_flight),
        peak: Arc::clone(&peak),
        delay: Duration::from_millis(60),
    };

    Mock::given(method("GET"))
        .respond_with(tracker)
        .expect(6)
        .mount(&server)
        .await;

    let guard = TempDirGuard::new("concurrency")?;
    let downloader = build_test_downloader(Vec::new(), fast_config(2, 0))?;

    let mut tasks = Vec::new();
    for idx in 0..6 {
        let url = format!("{}/file-{idx}.bin", server.uri());
        let dest = guard.path().join(format!("file-{idx}.bin"));
        let expected_body = format!("/file-{idx}.bin");
        let sha1 = hash_bytes(HashAlgorithm::Sha1, expected_body.as_bytes());
        tasks.push(
            DownloadTask::new(ResourceKind::AssetObject, url, dest)
                .with_hash(ExpectedHash::sha1(sha1)),
        );
    }

    let outcomes = downloader
        .download_batch(tasks, CancellationToken::new(), None)
        .await?;

    assert_eq!(outcomes.len(), 6);
    for (idx, outcome) in outcomes.iter().enumerate() {
        assert!(!outcome.skipped);
        assert!(outcome.destination.ends_with(format!("file-{idx}.bin")));
    }

    let observed_peak = peak.load(Ordering::SeqCst);
    assert!(
        observed_peak <= 2,
        "peak concurrency exceeded limit 2: {observed_peak}"
    );
    assert!(
        observed_peak >= 1,
        "expected at least 1 concurrent request, got {observed_peak}"
    );
    Ok(())
}

#[tokio::test]
async fn cancellation_aborts_in_flight_download_and_cleans_part() -> Result<()> {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/slow.jar"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_secs(3))
                .set_body_bytes(vec![0x55; 4096]),
        )
        .mount(&server)
        .await;

    let guard = TempDirGuard::new("cancel")?;
    let dest = guard.path().join("slow.jar");
    let url = format!("{}/slow.jar", server.uri());
    let downloader = build_test_downloader(Vec::new(), fast_config(4, 2))?;
    let task = DownloadTask::new(ResourceKind::ClientData, url, dest.clone());

    let cancel = CancellationToken::new();
    let trigger = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(60)).await;
        trigger.cancel();
    });

    let started = Instant::now();
    let result = downloader.download_file(&task, cancel, None).await;
    let elapsed = started.elapsed();

    assert!(matches!(result, Err(CoreError::Cancelled)));
    assert!(
        elapsed < Duration::from_secs(2),
        "cancellation took too long: {elapsed:?}"
    );
    assert!(!dest.exists());
    assert_no_part_files(guard.path())?;
    Ok(())
}

#[test]
fn part_file_path_returns_unique_part_suffix_each_call() {
    let dest = Path::new("dir").join("client.jar");
    let first = part_file_path(&dest);
    let second = part_file_path(&dest);
    assert_ne!(first, second);
    assert!(first.to_string_lossy().ends_with(".part"));
    assert!(second.to_string_lossy().ends_with(".part"));
}

#[tokio::test]
async fn batch_download_deduplicates_compatible_destinations() -> Result<()> {
    let server = MockServer::start().await;
    let payload_a = b"shared-resource-a".to_vec();
    let payload_b = b"unique-resource-b".to_vec();
    let sha1_a = hash_bytes(HashAlgorithm::Sha1, &payload_a);
    let sha1_b = hash_bytes(HashAlgorithm::Sha1, &payload_b);

    Mock::given(method("GET"))
        .and(path("/a.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(payload_a.clone()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/b.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(payload_b.clone()))
        .expect(1)
        .mount(&server)
        .await;

    let guard = TempDirGuard::new("batch-dedup")?;
    let dest_a = guard.path().join("a.jar");
    let dest_a_alias = if cfg!(windows) {
        PathBuf::from(dest_a.to_string_lossy().replace('\\', "/").to_uppercase())
    } else {
        dest_a.clone()
    };
    let dest_b = guard.path().join("b.jar");

    let url_a = format!("{}/a.jar", server.uri());
    let url_b = format!("{}/b.jar", server.uri());
    let tasks = vec![
        DownloadTask::new(ResourceKind::Library, url_a.clone(), dest_a.clone())
            .with_size(payload_a.len() as u64),
        DownloadTask::new(ResourceKind::Library, url_b, dest_b.clone())
            .with_hash(ExpectedHash::sha1(sha1_b)),
        DownloadTask::new(ResourceKind::Library, url_a, dest_a_alias.clone())
            .with_hash(ExpectedHash::sha1(sha1_a)),
    ];

    let downloader = build_test_downloader(Vec::new(), fast_config(4, 0))?;
    let outcomes = downloader
        .download_batch(tasks, CancellationToken::new(), None)
        .await?;

    assert_eq!(outcomes.len(), 3);
    assert_eq!(outcomes[0].destination, dest_a);
    assert_eq!(outcomes[1].destination, dest_b);
    assert_eq!(outcomes[2].destination, dest_a_alias);
    assert_eq!(outcomes[0].bytes, payload_a.len() as u64);
    assert_eq!(outcomes[2].bytes, payload_a.len() as u64);
    assert_no_part_files(guard.path())?;
    Ok(())
}

#[tokio::test]
async fn batch_download_rejects_conflicting_duplicate_destinations() -> Result<()> {
    let guard = TempDirGuard::new("batch-conflict")?;
    let dest = guard.path().join("dup.jar");
    let downloader = build_test_downloader(Vec::new(), fast_config(2, 0))?;

    let size_conflict = vec![
        DownloadTask::new(ResourceKind::Library, "https://example.com/a", &dest).with_size(10),
        DownloadTask::new(ResourceKind::Library, "https://example.com/a", &dest).with_size(20),
    ];
    let size_err = downloader
        .download_batch(size_conflict, CancellationToken::new(), None)
        .await;
    assert!(matches!(size_err, Err(CoreError::InvalidConfig { .. })));

    let hash_conflict = vec![
        DownloadTask::new(ResourceKind::Library, "https://example.com/a", &dest).with_hash(
            ExpectedHash::sha1("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
        ),
        DownloadTask::new(ResourceKind::Library, "https://example.com/a", &dest).with_hash(
            ExpectedHash::sha1("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"),
        ),
    ];
    let hash_err = downloader
        .download_batch(hash_conflict, CancellationToken::new(), None)
        .await;
    assert!(matches!(hash_err, Err(CoreError::InvalidConfig { .. })));
    Ok(())
}

#[tokio::test]
async fn local_io_error_aborts_without_fallback_or_retry() -> Result<()> {
    let mirror_server = MockServer::start().await;
    let official_server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/item.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"payload".to_vec()))
        .expect(1)
        .mount(&mirror_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/item.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"payload".to_vec()))
        .expect(0)
        .mount(&official_server)
        .await;

    let guard = TempDirGuard::new("io-abort")?;
    let dest = guard.path().join("occupied-dir");
    tokio::fs::create_dir_all(&dest)
        .await
        .map_err(|source| CoreError::Io {
            path: dest.clone(),
            source,
        })?;

    let mirror_url = format!("{}/item.jar", mirror_server.uri());
    let official_url = format!("{}/item.jar", official_server.uri());
    let downloader =
        build_test_downloader(vec![mirror_url, official_url.clone()], fast_config(2, 2))?;
    let task = DownloadTask::new(ResourceKind::Library, official_url, dest);

    let err = downloader
        .download_file(&task, CancellationToken::new(), None)
        .await;
    assert!(matches!(err, Err(CoreError::Io { .. })));
    assert_no_part_files(guard.path())?;
    Ok(())
}

#[tokio::test]
async fn fetch_text_with_mirror_falls_back_and_respects_cancel() -> Result<()> {
    let mirror_server = MockServer::start().await;
    let official_server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/meta.json"))
        .respond_with(ResponseTemplate::new(503))
        .expect(1)
        .mount(&mirror_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/meta.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string("ok-metadata"))
        .expect(1)
        .mount(&official_server)
        .await;

    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let mirror_url = format!("{}/meta.json", mirror_server.uri());
    let official_url = format!("{}/meta.json", official_server.uri());
    let provider = StaticMirrorProvider {
        candidates: vec![mirror_url, official_url.clone()],
    };

    let body = fetch_text_with_mirror(
        &client,
        &provider,
        ResourceKind::VersionMetadata,
        &official_url,
        &CancellationToken::new(),
    )
    .await?;
    assert_eq!(body, "ok-metadata");

    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let cancel_err = fetch_text_with_mirror(
        &client,
        &provider,
        ResourceKind::VersionMetadata,
        &official_url,
        &cancelled,
    )
    .await;
    assert!(matches!(cancel_err, Err(CoreError::Cancelled)));
    Ok(())
}

#[tokio::test]
async fn fetch_text_with_mirror_limited_rejects_oversized_content_length_and_stream() -> Result<()>
{
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/large.txt"))
        .respond_with(ResponseTemplate::new(200).set_body_string("0123456789abcdef"))
        .expect(1)
        .mount(&server)
        .await;

    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let url = format!("{}/large.txt", server.uri());
    let provider = StaticMirrorProvider {
        candidates: vec![url.clone()],
    };
    let len_err = fetch_text_with_mirror_limited(
        &client,
        &provider,
        ResourceKind::VersionMetadata,
        &url,
        8,
        &CancellationToken::new(),
    )
    .await;
    assert!(matches!(len_err, Err(CoreError::Mirror { .. })));

    // 启动仅返回 Transfer-Encoding: chunked 的本地 TCP 服务，验证流式累计上限拦截。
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
    let server_task = tokio::spawn(async move {
        if let Ok((mut socket, _)) = listener.accept().await {
            let mut req_buf = [0u8; 512];
            let _ = socket.read(&mut req_buf).await;
            let resp = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Type: text/plain\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
            let _ = socket.write_all(resp).await;
            let _ = socket.shutdown().await;
        }
    });

    let chunked_url = format!("http://{addr}/chunked.txt");
    let chunked_provider = StaticMirrorProvider {
        candidates: vec![chunked_url.clone()],
    };
    let chunk_err = fetch_text_with_mirror_limited(
        &client,
        &chunked_provider,
        ResourceKind::VersionMetadata,
        &chunked_url,
        8,
        &CancellationToken::new(),
    )
    .await;
    let _ = server_task.await;
    assert!(matches!(chunk_err, Err(CoreError::Mirror { .. })));
    Ok(())
}

type SuccessLog = Arc<Mutex<Vec<(String, Duration)>>>;
type FailureLog = Arc<Mutex<Vec<(String, bool)>>>;

/// 记录所有健康度上报事件的测试用镜像源提供者。
struct RecordingMirrorProvider {
    candidates: Vec<String>,
    successes: SuccessLog,
    failures: FailureLog,
}

impl RecordingMirrorProvider {
    fn new(candidates: Vec<String>) -> (Self, SuccessLog, FailureLog) {
        let successes = Arc::new(Mutex::new(Vec::new()));
        let failures = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                candidates,
                successes: Arc::clone(&successes),
                failures: Arc::clone(&failures),
            },
            successes,
            failures,
        )
    }
}

impl MirrorProvider for RecordingMirrorProvider {
    fn resolve_candidates(&self, _kind: ResourceKind, _official_url: &str) -> Result<Vec<String>> {
        Ok(self.candidates.clone())
    }

    fn report_success(&self, candidate_url: &str, latency: Duration) {
        if let Ok(mut guard) = self.successes.lock() {
            guard.push((candidate_url.to_owned(), latency));
        }
    }

    fn report_failure(&self, candidate_url: &str, is_rate_limited: bool) {
        if let Ok(mut guard) = self.failures.lock() {
            guard.push((candidate_url.to_owned(), is_rate_limited));
        }
    }
}

#[tokio::test]
async fn downloader_reports_mirror_health_for_success_429_500_404_and_hash_mismatch() -> Result<()>
{
    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let guard = TempDirGuard::new("mirror-health")?;
    let payload = b"healthy-artifact-payload".to_vec();
    let expected_sha1 = hash_bytes(HashAlgorithm::Sha1, &payload);

    // 1. 429 限流回退：上报 is_rate_limited = true，回退成功后上报官方源成功
    {
        let mirror_server = MockServer::start().await;
        let official_server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/a.jar"))
            .respond_with(ResponseTemplate::new(429))
            .expect(1)
            .mount(&mirror_server)
            .await;
        Mock::given(method("GET"))
            .and(path("/a.jar"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(payload.clone()))
            .expect(1)
            .mount(&official_server)
            .await;

        let mirror_url = format!("{}/a.jar", mirror_server.uri());
        let official_url = format!("{}/a.jar", official_server.uri());
        let (provider, successes, failures) =
            RecordingMirrorProvider::new(vec![mirror_url.clone(), official_url.clone()]);
        let downloader = Downloader::new(client.clone(), Arc::new(provider), fast_config(2, 0))?;
        let task = DownloadTask::new(
            ResourceKind::Library,
            official_url.clone(),
            guard.path().join("a.jar"),
        );

        downloader
            .download_file(&task, CancellationToken::new(), None)
            .await?;

        let recorded_failures = failures.lock().unwrap().clone();
        let recorded_successes = successes.lock().unwrap().clone();
        assert_eq!(recorded_failures, vec![(mirror_url, true)]);
        assert_eq!(recorded_successes.len(), 1);
        assert_eq!(recorded_successes[0].0, official_url);
    }

    // 2. 500 服务端错误回退：上报 is_rate_limited = false
    {
        let mirror_server = MockServer::start().await;
        let official_server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/b.jar"))
            .respond_with(ResponseTemplate::new(500))
            .expect(1)
            .mount(&mirror_server)
            .await;
        Mock::given(method("GET"))
            .and(path("/b.jar"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(payload.clone()))
            .expect(1)
            .mount(&official_server)
            .await;

        let mirror_url = format!("{}/b.jar", mirror_server.uri());
        let official_url = format!("{}/b.jar", official_server.uri());
        let (provider, successes, failures) =
            RecordingMirrorProvider::new(vec![mirror_url.clone(), official_url.clone()]);
        let downloader = Downloader::new(client.clone(), Arc::new(provider), fast_config(2, 0))?;
        let task = DownloadTask::new(
            ResourceKind::Library,
            official_url.clone(),
            guard.path().join("b.jar"),
        );

        downloader
            .download_file(&task, CancellationToken::new(), None)
            .await?;

        assert_eq!(failures.lock().unwrap().clone(), vec![(mirror_url, false)]);
        assert_eq!(successes.lock().unwrap().len(), 1);
        assert_eq!(successes.lock().unwrap()[0].0, official_url);
    }

    // 3. 404 单文件缺失回退：不触发主机级失败上报，但官方源成功照常上报
    {
        let mirror_server = MockServer::start().await;
        let official_server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/c.jar"))
            .respond_with(ResponseTemplate::new(404))
            .expect(1)
            .mount(&mirror_server)
            .await;
        Mock::given(method("GET"))
            .and(path("/c.jar"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(payload.clone()))
            .expect(1)
            .mount(&official_server)
            .await;

        let mirror_url = format!("{}/c.jar", mirror_server.uri());
        let official_url = format!("{}/c.jar", official_server.uri());
        let (provider, successes, failures) =
            RecordingMirrorProvider::new(vec![mirror_url, official_url.clone()]);
        let downloader = Downloader::new(client.clone(), Arc::new(provider), fast_config(2, 0))?;
        let task = DownloadTask::new(
            ResourceKind::Library,
            official_url.clone(),
            guard.path().join("c.jar"),
        );

        downloader
            .download_file(&task, CancellationToken::new(), None)
            .await?;

        assert!(failures.lock().unwrap().is_empty());
        assert_eq!(successes.lock().unwrap().len(), 1);
        assert_eq!(successes.lock().unwrap()[0].0, official_url);
    }

    // 4. 摘要不匹配回退：上报镜像失败（非限流）并上报官方源成功
    {
        let mirror_server = MockServer::start().await;
        let official_server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/d.jar"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"corrupted".to_vec()))
            .expect(1)
            .mount(&mirror_server)
            .await;
        Mock::given(method("GET"))
            .and(path("/d.jar"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(payload.clone()))
            .expect(1)
            .mount(&official_server)
            .await;

        let mirror_url = format!("{}/d.jar", mirror_server.uri());
        let official_url = format!("{}/d.jar", official_server.uri());
        let (provider, successes, failures) =
            RecordingMirrorProvider::new(vec![mirror_url.clone(), official_url.clone()]);
        let downloader = Downloader::new(client.clone(), Arc::new(provider), fast_config(2, 0))?;
        let task = DownloadTask::new(
            ResourceKind::Library,
            official_url.clone(),
            guard.path().join("d.jar"),
        )
        .with_hash(ExpectedHash::sha1(expected_sha1));

        downloader
            .download_file(&task, CancellationToken::new(), None)
            .await?;

        assert_eq!(failures.lock().unwrap().clone(), vec![(mirror_url, false)]);
        assert_eq!(successes.lock().unwrap().len(), 1);
        assert_eq!(successes.lock().unwrap()[0].0, official_url);
    }

    // 5. 本地 I/O 失败：不向镜像健康追踪器上报成功或失败
    {
        let mirror_server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/e.jar"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(payload))
            .expect(1)
            .mount(&mirror_server)
            .await;

        let occupied = guard.path().join("occupied-health-dir");
        tokio::fs::create_dir_all(&occupied)
            .await
            .map_err(|source| CoreError::Io {
                path: occupied.clone(),
                source,
            })?;

        let mirror_url = format!("{}/e.jar", mirror_server.uri());
        let (provider, successes, failures) =
            RecordingMirrorProvider::new(vec![mirror_url.clone()]);
        let downloader = Downloader::new(client, Arc::new(provider), fast_config(2, 0))?;
        let task = DownloadTask::new(ResourceKind::Library, mirror_url, occupied);

        let err = downloader
            .download_file(&task, CancellationToken::new(), None)
            .await;
        assert!(matches!(err, Err(CoreError::Io { .. })));
        assert!(failures.lock().unwrap().is_empty());
        assert!(successes.lock().unwrap().is_empty());
    }

    Ok(())
}

/// 模拟批量下载场景下的镜像熔断提供者：收到镜像 429 反馈后，将后续任务直接路由至官方源。
struct CooldownMirrorProvider {
    mirror_base: String,
    official_base: String,
    mirror_cooled: Arc<std::sync::atomic::AtomicBool>,
}

impl MirrorProvider for CooldownMirrorProvider {
    fn resolve_candidates(&self, _kind: ResourceKind, official_url: &str) -> Result<Vec<String>> {
        let suffix = official_url
            .strip_prefix(&self.official_base)
            .unwrap_or(official_url);
        let mirror_url = format!("{}{suffix}", self.mirror_base);
        if self.mirror_cooled.load(Ordering::SeqCst) {
            Ok(vec![official_url.to_owned(), mirror_url])
        } else {
            Ok(vec![mirror_url, official_url.to_owned()])
        }
    }

    fn report_failure(&self, candidate_url: &str, is_rate_limited: bool) {
        if is_rate_limited && candidate_url.starts_with(&self.mirror_base) {
            self.mirror_cooled.store(true, Ordering::SeqCst);
        }
    }
}

#[tokio::test]
async fn batch_download_bypasses_cooled_down_mirror_after_429() -> Result<()> {
    let mirror_server = MockServer::start().await;
    let official_server = MockServer::start().await;

    // 镜像源持续返回 429，但只应被第 1 个任务撞到 1 次，后续 4 个任务直接绕过
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(429))
        .expect(1)
        .mount(&mirror_server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"ok".to_vec()))
        .expect(5)
        .mount(&official_server)
        .await;

    let guard = TempDirGuard::new("batch-429-cooldown")?;
    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let provider = Arc::new(CooldownMirrorProvider {
        mirror_base: mirror_server.uri(),
        official_base: official_server.uri(),
        mirror_cooled: Arc::new(std::sync::atomic::AtomicBool::new(false)),
    });
    let downloader = Downloader::new(client, provider, fast_config(1, 0))?;

    let tasks: Vec<DownloadTask> = (0..5)
        .map(|idx| {
            DownloadTask::new(
                ResourceKind::AssetObject,
                format!("{}/file-{idx}.bin", official_server.uri()),
                guard.path().join(format!("file-{idx}.bin")),
            )
        })
        .collect();

    let outcomes = downloader
        .download_batch(tasks, CancellationToken::new(), None)
        .await?;
    assert_eq!(outcomes.len(), 5);
    for (idx, outcome) in outcomes.iter().enumerate() {
        assert_eq!(
            outcome.source_url.as_deref(),
            Some(format!("{}/file-{idx}.bin", official_server.uri()).as_str())
        );
    }
    Ok(())
}
