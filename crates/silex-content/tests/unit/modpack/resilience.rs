//! `.mrpack` 整合包导入镜像路由、弱网重试与失败自动回滚单元测试。

use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use silex_core::net::{
    DownloaderConfig, HttpClientOptions, MirrorProvider, ResourceKind, build_http_client,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use crate::error::ContentError;
use crate::modpack::{
    MRPACK_INDEX_FILE_NAME, MrpackFile, MrpackHashes, MrpackImportOptions, MrpackIndex,
    import_mrpack,
};
use crate::store::{ResourceManager, compute_hashes_from_bytes};
use crate::test_common::{TempDirGuard, write_zip_file};

struct CdnRewriteMirror {
    base_url: String,
    success_reports: Arc<AtomicUsize>,
    failure_reports: Arc<AtomicUsize>,
}

impl MirrorProvider for CdnRewriteMirror {
    fn resolve_candidates(
        &self,
        kind: ResourceKind,
        official_url: &str,
    ) -> silex_core::Result<Vec<String>> {
        if kind == ResourceKind::CommunityCdn
            && let Some(rest) = official_url.strip_prefix("https://cdn.modrinth.com/")
        {
            return Ok(vec![
                format!("{}/mcim-mirror/{rest}", self.base_url),
                format!("{}/official-fallback/{rest}", self.base_url),
            ]);
        }
        Ok(vec![official_url.to_owned()])
    }

    fn report_success(&self, _candidate_url: &str, _latency: Duration) {
        self.success_reports.fetch_add(1, Ordering::Relaxed);
    }

    fn report_failure(&self, _candidate_url: &str, _is_rate_limited: bool) {
        self.failure_reports.fetch_add(1, Ordering::Relaxed);
    }
}

struct FlakyResponder {
    fail_times: usize,
    hits: Arc<AtomicUsize>,
    body: Vec<u8>,
}

impl Respond for FlakyResponder {
    fn respond(&self, _request: &Request) -> ResponseTemplate {
        let current = self.hits.fetch_add(1, Ordering::SeqCst);
        if current < self.fail_times {
            ResponseTemplate::new(503)
        } else {
            ResponseTemplate::new(200).set_body_bytes(self.body.clone())
        }
    }
}

fn fast_retry_config(max_retries: usize) -> DownloaderConfig {
    DownloaderConfig {
        max_retries,
        initial_backoff: Duration::from_millis(5),
        max_backoff: Duration::from_millis(20),
        ..DownloaderConfig::default()
    }
}

#[tokio::test]
async fn routes_pack_downloads_through_mirror_provider_with_fallback() {
    let server = MockServer::start().await;
    let temp = TempDirGuard::new("mrpack-mirror-route");
    let mgr = ResourceManager::from_root(temp.path()).unwrap();
    let http = build_http_client(&HttpClientOptions::default()).unwrap();

    let mod_bytes = b"mirror-routed-mod-payload";
    let h = compute_hashes_from_bytes(mod_bytes);

    // 镜像优先命中失败后自动回退到候选列表中的下一源并上报健康状态
    Mock::given(method("GET"))
        .and(path("/mcim-mirror/data/demo/mod.jar"))
        .respond_with(ResponseTemplate::new(502))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/official-fallback/data/demo/mod.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(mod_bytes.as_slice()))
        .mount(&server)
        .await;

    let index = MrpackIndex {
        format_version: 1,
        game: "minecraft".to_owned(),
        version_id: "1.0.0".to_owned(),
        name: "MirrorPack".to_owned(),
        summary: None,
        files: vec![MrpackFile {
            path: "mods/demo.jar".to_owned(),
            hashes: MrpackHashes {
                sha1: h.sha1,
                sha512: h.sha512,
            },
            env: None,
            downloads: vec!["https://cdn.modrinth.com/data/demo/mod.jar".to_owned()],
            file_size: h.size,
        }],
        dependencies: BTreeMap::from([("minecraft".to_owned(), "1.21.1".to_owned())]),
    };
    let pack_path = temp.path().join("mirror.mrpack");
    write_zip_file(
        &pack_path,
        &[(MRPACK_INDEX_FILE_NAME, &serde_json::to_vec(&index).unwrap())],
    );

    let success_reports = Arc::new(AtomicUsize::new(0));
    let failure_reports = Arc::new(AtomicUsize::new(0));
    let mirror = Arc::new(CdnRewriteMirror {
        base_url: server.uri(),
        success_reports: Arc::clone(&success_reports),
        failure_reports: Arc::clone(&failure_reports),
    });

    let report = import_mrpack(
        &pack_path,
        &mgr,
        &http,
        &MrpackImportOptions {
            install_game_and_loader: false,
            mirror: Some(mirror),
            downloader_config: fast_retry_config(1),
            ..MrpackImportOptions::default()
        },
        CancellationToken::new(),
    )
    .await
    .unwrap();

    assert_eq!(report.downloaded_files, 1);
    assert!(report.instance.instance_dir.join("mods/demo.jar").is_file());
    assert!(failure_reports.load(Ordering::Relaxed) >= 1);
    assert_eq!(success_reports.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn retries_transient_download_failures_and_succeeds() {
    let server = MockServer::start().await;
    let temp = TempDirGuard::new("mrpack-retry");
    let mgr = ResourceManager::from_root(temp.path()).unwrap();
    let http = build_http_client(&HttpClientOptions::default()).unwrap();

    let mod_bytes = b"flaky-network-recovered-mod";
    let h = compute_hashes_from_bytes(mod_bytes);
    let hits = Arc::new(AtomicUsize::new(0));

    Mock::given(method("GET"))
        .and(path("/flaky/mod.jar"))
        .respond_with(FlakyResponder {
            fail_times: 2,
            hits: Arc::clone(&hits),
            body: mod_bytes.to_vec(),
        })
        .mount(&server)
        .await;

    let index = MrpackIndex {
        format_version: 1,
        game: "minecraft".to_owned(),
        version_id: "1.0.0".to_owned(),
        name: "RetryPack".to_owned(),
        summary: None,
        files: vec![MrpackFile {
            path: "mods/flaky.jar".to_owned(),
            hashes: MrpackHashes {
                sha1: h.sha1,
                sha512: h.sha512,
            },
            env: None,
            downloads: vec![format!("{}/flaky/mod.jar", server.uri())],
            file_size: h.size,
        }],
        dependencies: BTreeMap::from([("minecraft".to_owned(), "1.21.1".to_owned())]),
    };
    let pack_path = temp.path().join("retry.mrpack");
    write_zip_file(
        &pack_path,
        &[
            (MRPACK_INDEX_FILE_NAME, &serde_json::to_vec(&index).unwrap()),
            ("overrides/options.txt", b"renderDistance:24\n"),
        ],
    );

    let report = import_mrpack(
        &pack_path,
        &mgr,
        &http,
        &MrpackImportOptions {
            install_game_and_loader: false,
            downloader_config: fast_retry_config(2),
            ..MrpackImportOptions::default()
        },
        CancellationToken::new(),
    )
    .await
    .unwrap();

    assert_eq!(hits.load(Ordering::SeqCst), 3);
    assert_eq!(report.downloaded_files, 1);
    assert_eq!(
        fs::read_to_string(report.instance.instance_dir.join("options.txt")).unwrap(),
        "renderDistance:24\n"
    );
}

#[tokio::test]
async fn rolls_back_incomplete_instance_on_failure_and_reuses_cached_blobs_on_reimport() {
    let server = MockServer::start().await;
    let temp = TempDirGuard::new("mrpack-rollback");
    let mgr = ResourceManager::from_root(temp.path()).unwrap();
    let http = build_http_client(&HttpClientOptions::default()).unwrap();

    let ok_bytes = b"already-downloaded-mod-a";
    let ok_h = compute_hashes_from_bytes(ok_bytes);
    let fail_bytes = b"mod-b-after-network-recovery";
    let fail_h = compute_hashes_from_bytes(fail_bytes);
    let mod_b_hits = Arc::new(AtomicUsize::new(0));

    Mock::given(method("GET"))
        .and(path("/mods/a.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(ok_bytes.as_slice()))
        .mount(&server)
        .await;
    // 前 2 次请求返回 503（使首次仅 1 次重试的导入必败），第 3 次起恢复 200
    Mock::given(method("GET"))
        .and(path("/mods/b.jar"))
        .respond_with(FlakyResponder {
            fail_times: 2,
            hits: Arc::clone(&mod_b_hits),
            body: fail_bytes.to_vec(),
        })
        .mount(&server)
        .await;

    let index = MrpackIndex {
        format_version: 1,
        game: "minecraft".to_owned(),
        version_id: "1.0.0".to_owned(),
        name: "MC-WAR".to_owned(),
        summary: None,
        files: vec![
            MrpackFile {
                path: "mods/a.jar".to_owned(),
                hashes: MrpackHashes {
                    sha1: ok_h.sha1,
                    sha512: ok_h.sha512,
                },
                env: None,
                downloads: vec![format!("{}/mods/a.jar", server.uri())],
                file_size: ok_h.size,
            },
            MrpackFile {
                path: "mods/b.jar".to_owned(),
                hashes: MrpackHashes {
                    sha1: fail_h.sha1,
                    sha512: fail_h.sha512,
                },
                env: None,
                downloads: vec![format!("{}/mods/b.jar", server.uri())],
                file_size: fail_h.size,
            },
        ],
        dependencies: BTreeMap::from([("minecraft".to_owned(), "1.21.1".to_owned())]),
    };
    let pack_path = temp.path().join("mc-war.mrpack");
    write_zip_file(
        &pack_path,
        &[
            (MRPACK_INDEX_FILE_NAME, &serde_json::to_vec(&index).unwrap()),
            ("overrides/options.txt", b"key_key.sneak:key.keyboard.c\n"),
            (
                "overrides/config/chloride-client.toml",
                b"entityWhitelist = [\"superbwarfare:all\"]\n",
            ),
        ],
    );

    // 首次导入（顺序并发 1，先下完 a.jar，再在 b.jar 失败）应触发回滚，不残留半成品实例
    let first_err = import_mrpack(
        &pack_path,
        &mgr,
        &http,
        &MrpackImportOptions {
            install_game_and_loader: false,
            max_concurrency: 1,
            downloader_config: fast_retry_config(1),
            ..MrpackImportOptions::default()
        },
        CancellationToken::new(),
    )
    .await;
    assert!(first_err.is_err());
    assert!(
        mgr.instances().list().unwrap().instances.is_empty(),
        "导入失败后不得在实例列表中残留缺少 overrides 的半成品实例"
    );

    // 重新导入时：已入库的 a.jar 自动去重复用，b.jar 恢复下载，最终仅存在唯一完整实例且包含 overrides
    let report = import_mrpack(
        &pack_path,
        &mgr,
        &http,
        &MrpackImportOptions {
            install_game_and_loader: false,
            max_concurrency: 1,
            downloader_config: fast_retry_config(1),
            ..MrpackImportOptions::default()
        },
        CancellationToken::new(),
    )
    .await
    .unwrap();

    assert_eq!(mgr.instances().list().unwrap().instances.len(), 1);
    assert_eq!(report.deduplicated_files, 1);
    assert_eq!(report.downloaded_files, 1);
    assert_eq!(
        fs::read_to_string(report.instance.instance_dir.join("options.txt")).unwrap(),
        "key_key.sneak:key.keyboard.c\n"
    );
    assert_eq!(
        fs::read_to_string(
            report
                .instance
                .instance_dir
                .join("config/chloride-client.toml")
        )
        .unwrap(),
        "entityWhitelist = [\"superbwarfare:all\"]\n"
    );
}

#[tokio::test]
async fn mirror_404_fallback_does_not_report_mirror_failure() {
    let server = MockServer::start().await;
    let temp = TempDirGuard::new("mrpack-mirror-404");
    let mgr = ResourceManager::from_root(temp.path()).unwrap();
    let http = build_http_client(&HttpClientOptions::default()).unwrap();

    let mod_bytes = b"not-yet-synced-on-mcim-mod";
    let h = compute_hashes_from_bytes(mod_bytes);

    Mock::given(method("GET"))
        .and(path("/mcim-mirror/data/unsynced/mod.jar"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/official-fallback/data/unsynced/mod.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(mod_bytes.as_slice()))
        .mount(&server)
        .await;

    let index = MrpackIndex {
        format_version: 1,
        game: "minecraft".to_owned(),
        version_id: "1.0.0".to_owned(),
        name: "Mirror404Pack".to_owned(),
        summary: None,
        files: vec![MrpackFile {
            path: "mods/unsynced.jar".to_owned(),
            hashes: MrpackHashes {
                sha1: h.sha1,
                sha512: h.sha512,
            },
            env: None,
            downloads: vec!["https://cdn.modrinth.com/data/unsynced/mod.jar".to_owned()],
            file_size: h.size,
        }],
        dependencies: BTreeMap::from([("minecraft".to_owned(), "1.21.1".to_owned())]),
    };
    let pack_path = temp.path().join("mirror-404.mrpack");
    write_zip_file(
        &pack_path,
        &[(MRPACK_INDEX_FILE_NAME, &serde_json::to_vec(&index).unwrap())],
    );

    let success_reports = Arc::new(AtomicUsize::new(0));
    let failure_reports = Arc::new(AtomicUsize::new(0));
    let mirror = Arc::new(CdnRewriteMirror {
        base_url: server.uri(),
        success_reports: Arc::clone(&success_reports),
        failure_reports: Arc::clone(&failure_reports),
    });

    let report = import_mrpack(
        &pack_path,
        &mgr,
        &http,
        &MrpackImportOptions {
            install_game_and_loader: false,
            mirror: Some(mirror),
            downloader_config: fast_retry_config(1),
            ..MrpackImportOptions::default()
        },
        CancellationToken::new(),
    )
    .await
    .unwrap();

    assert_eq!(report.downloaded_files, 1);
    assert_eq!(
        failure_reports.load(Ordering::Relaxed),
        0,
        "HTTP 404 不得触发镜像 report_failure"
    );
    assert_eq!(success_reports.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn resumes_partial_download_with_range_and_verifies_full_hashes() {
    let payload: Vec<u8> = (0u8..=255).cycle().take(4096).collect();
    let split_at = 1500usize;
    let h = compute_hashes_from_bytes(&payload);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let saw_valid_range = Arc::new(AtomicBool::new(false));
    let saw_range_flag = Arc::clone(&saw_valid_range);
    let server_payload = payload.clone();

    let server_task = tokio::spawn(async move {
        // 首次连接：声明完整 Content-Length 但只发送前 split_at 字节后直接断开
        let (mut stream1, _) = listener.accept().await.unwrap();
        let mut req_buf = vec![0u8; 4096];
        let _n = stream1.read(&mut req_buf).await.unwrap();
        let header1 = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            server_payload.len()
        );
        stream1.write_all(header1.as_bytes()).await.unwrap();
        stream1
            .write_all(&server_payload[..split_at])
            .await
            .unwrap();
        stream1.flush().await.unwrap();
        drop(stream1);

        // 第二次连接：校验 Range 请求头并返回 206 Partial Content 补齐剩余字节
        let (mut stream2, _) = listener.accept().await.unwrap();
        let mut req_buf2 = vec![0u8; 4096];
        let n = stream2.read(&mut req_buf2).await.unwrap();
        let req_text = String::from_utf8_lossy(&req_buf2[..n]).to_ascii_lowercase();
        let expected_range = format!("range: bytes={split_at}-");
        if req_text.contains(&expected_range) {
            saw_range_flag.store(true, Ordering::SeqCst);
        }
        let remaining = &server_payload[split_at..];
        let header2 = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            split_at,
            server_payload.len() - 1,
            server_payload.len(),
            remaining.len()
        );
        stream2.write_all(header2.as_bytes()).await.unwrap();
        stream2.write_all(remaining).await.unwrap();
        stream2.flush().await.unwrap();
        drop(stream2);
    });

    let temp = TempDirGuard::new("mrpack-range-resume");
    let mgr = ResourceManager::from_root(temp.path()).unwrap();
    let http = build_http_client(&HttpClientOptions::default()).unwrap();

    let index = MrpackIndex {
        format_version: 1,
        game: "minecraft".to_owned(),
        version_id: "1.0.0".to_owned(),
        name: "RangeResumePack".to_owned(),
        summary: None,
        files: vec![MrpackFile {
            path: "mods/resumed.jar".to_owned(),
            hashes: MrpackHashes {
                sha1: h.sha1,
                sha512: h.sha512,
            },
            env: None,
            downloads: vec![format!("http://{addr}/mods/resumed.jar")],
            file_size: h.size,
        }],
        dependencies: BTreeMap::from([("minecraft".to_owned(), "1.21.1".to_owned())]),
    };
    let pack_path = temp.path().join("range-resume.mrpack");
    write_zip_file(
        &pack_path,
        &[(MRPACK_INDEX_FILE_NAME, &serde_json::to_vec(&index).unwrap())],
    );

    let report = import_mrpack(
        &pack_path,
        &mgr,
        &http,
        &MrpackImportOptions {
            install_game_and_loader: false,
            downloader_config: fast_retry_config(2),
            ..MrpackImportOptions::default()
        },
        CancellationToken::new(),
    )
    .await
    .unwrap();
    server_task.await.unwrap();

    assert!(saw_valid_range.load(Ordering::SeqCst));
    assert_eq!(report.downloaded_files, 1);
    assert_eq!(
        fs::read(report.instance.instance_dir.join("mods/resumed.jar")).unwrap(),
        payload
    );
}

#[tokio::test]
async fn partial_pack_failure_continues_remaining_files_into_cas_and_summarizes_errors() {
    let server = MockServer::start().await;
    let temp = TempDirGuard::new("mrpack-best-effort");
    let mgr = ResourceManager::from_root(temp.path()).unwrap();
    let http = build_http_client(&HttpClientOptions::default()).unwrap();

    let ok_a_bytes = b"best-effort-ok-mod-a";
    let ok_a_h = compute_hashes_from_bytes(ok_a_bytes);
    let ok_b_bytes = b"best-effort-ok-mod-b";
    let ok_b_h = compute_hashes_from_bytes(ok_b_bytes);

    // 失败文件两个候选源分别返回 502 / 503，验证多候选诊断保留
    Mock::given(method("GET"))
        .and(path("/mcim-mirror/data/broken/fail.jar"))
        .respond_with(ResponseTemplate::new(502))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/official-fallback/data/broken/fail.jar"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;

    // 其余两个文件带延迟返回 200，验证不会因 fail.jar 立即失败而被取消
    Mock::given(method("GET"))
        .and(path("/mods/ok-a.jar"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(40))
                .set_body_bytes(ok_a_bytes.as_slice()),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/mods/ok-b.jar"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(40))
                .set_body_bytes(ok_b_bytes.as_slice()),
        )
        .mount(&server)
        .await;

    let index = MrpackIndex {
        format_version: 1,
        game: "minecraft".to_owned(),
        version_id: "1.0.0".to_owned(),
        name: "BestEffortPack".to_owned(),
        summary: None,
        files: vec![
            MrpackFile {
                path: "mods/fail.jar".to_owned(),
                hashes: MrpackHashes::default(),
                env: None,
                downloads: vec!["https://cdn.modrinth.com/data/broken/fail.jar".to_owned()],
                file_size: 128,
            },
            MrpackFile {
                path: "mods/ok-a.jar".to_owned(),
                hashes: MrpackHashes {
                    sha1: ok_a_h.sha1,
                    sha512: ok_a_h.sha512.clone(),
                },
                env: None,
                downloads: vec![format!("{}/mods/ok-a.jar", server.uri())],
                file_size: ok_a_h.size,
            },
            MrpackFile {
                path: "mods/ok-b.jar".to_owned(),
                hashes: MrpackHashes {
                    sha1: ok_b_h.sha1,
                    sha512: ok_b_h.sha512.clone(),
                },
                env: None,
                downloads: vec![format!("{}/mods/ok-b.jar", server.uri())],
                file_size: ok_b_h.size,
            },
        ],
        dependencies: BTreeMap::from([("minecraft".to_owned(), "1.21.1".to_owned())]),
    };
    let pack_path = temp.path().join("best-effort.mrpack");
    write_zip_file(
        &pack_path,
        &[(MRPACK_INDEX_FILE_NAME, &serde_json::to_vec(&index).unwrap())],
    );

    let mirror = Arc::new(CdnRewriteMirror {
        base_url: server.uri(),
        success_reports: Arc::new(AtomicUsize::new(0)),
        failure_reports: Arc::new(AtomicUsize::new(0)),
    });

    let err = import_mrpack(
        &pack_path,
        &mgr,
        &http,
        &MrpackImportOptions {
            install_game_and_loader: false,
            mirror: Some(mirror),
            max_concurrency: 4,
            downloader_config: fast_retry_config(0),
            ..MrpackImportOptions::default()
        },
        CancellationToken::new(),
    )
    .await
    .unwrap_err();

    let detail = match err {
        ContentError::Modpack { detail } => detail,
        other => {
            assert!(
                matches!(other, ContentError::Modpack { .. }),
                "expected Modpack summary error, got {other:?}"
            );
            String::new()
        }
    };
    assert!(detail.contains("1/3 files failed"), "detail={detail}");
    assert!(detail.contains("mods/fail.jar"), "detail={detail}");
    assert!(detail.contains("HTTP 502"), "detail={detail}");
    assert!(detail.contains("HTTP 503"), "detail={detail}");

    // 其余两个成功文件已入库全局 CAS（即使半成品实例已回滚）
    assert!(mgr.instances().list().unwrap().instances.is_empty());
    let blob_a = mgr
        .index()
        .get_blob_by_sha512(&ok_a_h.sha512)
        .unwrap()
        .expect("ok-a.jar should be stored in global CAS");
    assert!(mgr.blobs().contains(&blob_a.hashes.sha256).unwrap());
    let blob_b = mgr
        .index()
        .get_blob_by_sha512(&ok_b_h.sha512)
        .unwrap()
        .expect("ok-b.jar should be stored in global CAS");
    assert!(mgr.blobs().contains(&blob_b.hashes.sha256).unwrap());
}
