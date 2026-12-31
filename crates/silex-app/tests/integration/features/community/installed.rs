//! 已安装社区资源快照匹配与哈希负缓存端到端单元测试。

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use silex_app::test_support::features::community::InstalledResourcesSnapshot;
use silex_content::cache::{DEFAULT_MAX_CACHE_BYTES, RemoteCache};
use silex_content::modrinth::{
    FileHashes, HashAlgorithmKind, ModrinthClient, ModrinthClientConfig, ProjectVersion,
    VersionFile, VersionType,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

fn make_version(id: &str, sha1: &str, sha512: &str) -> ProjectVersion {
    ProjectVersion {
        id: id.to_owned(),
        project_id: "proj-a".to_owned(),
        name: "v1".to_owned(),
        version_number: "1.0.0".to_owned(),
        changelog: None,
        version_type: VersionType::Release,
        loaders: vec!["fabric".to_owned()],
        game_versions: vec!["1.21.1".to_owned()],
        featured: false,
        downloads: 0,
        date_published: Some(String::new()),
        files: vec![VersionFile {
            url: "https://example.invalid/a.jar".to_owned(),
            filename: "a.jar".to_owned(),
            primary: true,
            size: 100,
            file_type: None,
            hashes: FileHashes {
                sha1: sha1.to_owned(),
                sha512: sha512.to_owned(),
            },
        }],
        dependencies: Vec::new(),
    }
}

#[test]
fn matches_by_project_id_version_id_and_file_hashes() {
    let mut snap = InstalledResourcesSnapshot::default();
    snap.project_ids.insert("proj-a".to_owned());
    snap.version_ids.insert("ver-1".to_owned());
    snap.sha1s.insert("deadbeef".to_owned());
    snap.sha512s.insert("cafebabe".to_owned());

    assert!(snap.is_project_installed("proj-a"));
    assert!(!snap.is_project_installed("proj-b"));
    assert!(snap.is_version_installed(&make_version("ver-1", "", "")));
    assert!(snap.is_version_installed(&make_version("ver-2", "DEADBEEF", "")));
    assert!(snap.is_version_installed(&make_version("ver-3", "", "CAFEBABE")));
    assert!(!snap.is_version_installed(&make_version("ver-4", "0000", "1111")));
}

struct InstalledTempDir(PathBuf);

impl InstalledTempDir {
    fn new(prefix: &str) -> std::io::Result<Self> {
        let dir = std::env::temp_dir().join(format!("silex_inst_{prefix}_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for InstalledTempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

async fn spawn_hash_lookup_mock_server(
    known_hash: String,
    request_count: Arc<AtomicUsize>,
    last_body: Arc<std::sync::Mutex<String>>,
) -> std::io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    tokio::spawn(async move {
        for _ in 0..4 {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let known = known_hash.clone();
            let counter = Arc::clone(&request_count);
            let body_slot = Arc::clone(&last_body);
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                let mut content_length: Option<usize> = None;
                let mut header_end: Option<usize> = None;
                loop {
                    let Ok(n) = stream.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    if header_end.is_none()
                        && let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        header_end = Some(pos + 4);
                        let headers = String::from_utf8_lossy(&raw[..pos]);
                        for line in headers.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length")
                            {
                                content_length = v.trim().parse::<usize>().ok();
                            }
                        }
                    }
                    if let (Some(h_end), Some(cl)) = (header_end, content_length)
                        && raw.len() >= h_end + cl
                    {
                        break;
                    }
                    if header_end.is_some() && content_length.is_none() {
                        break;
                    }
                }
                counter.fetch_add(1, Ordering::SeqCst);
                let req = String::from_utf8_lossy(&raw).into_owned();
                if let Ok(mut guard) = body_slot.lock() {
                    *guard = req.clone();
                }

                let response_body = if req.contains(&known) {
                    format!(
                        r#"{{"{known}":{{"id":"ver-known","project_id":"proj-known","name":"1.0","version_number":"1.0","version_type":"release","loaders":["fabric"],"game_versions":["1.21.1"],"featured":false,"downloads":10,"files":[],"dependencies":[]}}}}"#
                    )
                } else {
                    "{}".to_owned()
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response_body}",
                    response_body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });

    Ok(format!("http://{addr}"))
}

#[tokio::test]
async fn hash_miss_negative_cache_skips_repeat_modrinth_lookup_for_unknown_hashes()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = InstalledTempDir::new("hash_miss_e2e")?;
    let cache = Arc::new(RemoteCache::open_in_memory(
        tmp.0.join("images"),
        DEFAULT_MAX_CACHE_BYTES,
    )?);

    let known_hash = "1".repeat(128);
    let unknown_hash = "2".repeat(128);
    let another_unknown_hash = "3".repeat(128);

    let request_count = Arc::new(AtomicUsize::new(0));
    let last_body = Arc::new(std::sync::Mutex::new(String::new()));
    let base_url = spawn_hash_lookup_mock_server(
        known_hash.clone(),
        Arc::clone(&request_count),
        Arc::clone(&last_body),
    )
    .await?;
    let api = ModrinthClient::with_config(
        reqwest::Client::default(),
        ModrinthClientConfig {
            base_url: format!("{base_url}/v2"),
            ..ModrinthClientConfig::default()
        },
    );

    // 1. 首次批量反查：known_hash 命中，unknown_hash 未命中并写入 modrinth:hash_miss 负缓存
    let round1_candidates = vec![known_hash.clone(), unknown_hash.clone()];
    let round1_query: Vec<String> = round1_candidates
        .into_iter()
        .filter(|h| !cache.is_hash_miss("sha512", h).unwrap_or(false))
        .collect();
    assert_eq!(round1_query.len(), 2);

    let found1 = api
        .get_versions_by_hashes(
            &round1_query,
            HashAlgorithmKind::Sha512,
            CancellationToken::new(),
        )
        .await?;
    assert_eq!(request_count.load(Ordering::SeqCst), 1);
    assert!(found1.contains_key(&known_hash));
    assert!(!found1.contains_key(&unknown_hash));

    let matched1: HashSet<String> = found1.keys().map(|k| k.to_ascii_lowercase()).collect();
    let missed1: Vec<String> = round1_query
        .into_iter()
        .filter(|h| !matched1.contains(&h.to_ascii_lowercase()))
        .collect();
    assert_eq!(missed1, vec![unknown_hash.clone()]);
    cache.put_hash_misses_batch("sha512", &missed1)?;
    assert!(cache.is_hash_miss("sha512", &unknown_hash)?);

    // 2. 二次查询同一未知哈希：负缓存命中直接跳过，不触发任何网络请求
    let round2_query: Vec<String> = vec![unknown_hash.clone()]
        .into_iter()
        .filter(|h| !cache.is_hash_miss("sha512", h).unwrap_or(false))
        .collect();
    assert!(round2_query.is_empty());
    assert_eq!(request_count.load(Ordering::SeqCst), 1);

    // 3. 混合查询已负缓存哈希与新未知哈希：仅新哈希发起远端请求，旧未知哈希被过滤
    let round3_query: Vec<String> = vec![unknown_hash.clone(), another_unknown_hash.clone()]
        .into_iter()
        .filter(|h| !cache.is_hash_miss("sha512", h).unwrap_or(false))
        .collect();
    assert_eq!(round3_query, vec![another_unknown_hash.clone()]);

    let found3 = api
        .get_versions_by_hashes(
            &round3_query,
            HashAlgorithmKind::Sha512,
            CancellationToken::new(),
        )
        .await?;
    assert!(found3.is_empty());
    assert_eq!(request_count.load(Ordering::SeqCst), 2);
    if let Ok(req_text) = last_body.lock() {
        assert!(req_text.contains(&another_unknown_hash));
        assert!(!req_text.contains(&unknown_hash));
    }

    Ok(())
}
