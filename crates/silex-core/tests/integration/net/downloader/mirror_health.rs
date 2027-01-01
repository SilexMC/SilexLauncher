//! 镜像文本拉取与健康度上报/限流熔断集成测试。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use silex_core::config::ProxyConfig;
use silex_core::error::{CoreError, Result};
use silex_core::net::{
    DownloadTask, Downloader, ExpectedHash, HashAlgorithm, MirrorProvider, ResourceKind,
    build_http_client_for_proxy, fetch_text_with_mirror, fetch_text_with_mirror_limited,
    hash_bytes,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{StaticMirrorProvider, TempDirGuard, fast_config};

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
            drop(socket.read(&mut req_buf).await);
            let resp = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Type: text/plain\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
            drop(socket.write_all(resp).await);
            drop(socket.shutdown().await);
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
    drop(server_task.await);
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
    mirror_cooled: Arc<AtomicBool>,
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
        mirror_cooled: Arc::new(AtomicBool::new(false)),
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
