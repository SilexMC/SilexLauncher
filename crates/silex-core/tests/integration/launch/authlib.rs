//! `authlib-injector` 自动下载、SHA-256 校验、镜像回退与缓存复用集成测试。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use silex_core::auth::{AccountKind, AccountSummary};
use silex_core::config::LauncherPaths;
use silex_core::launch::{
    AUTHLIB_INJECTOR_JAR_FILENAME, AUTHLIB_INJECTOR_META_FILENAME, AuthlibInjectorRequest,
    AuthlibInjectorSpec, ensure_authlib_injector_jar_from_url,
};
use silex_core::net::{
    DownloaderConfig, HashAlgorithm, MirrorProvider, ResourceKind, hash_bytes, part_file_path,
};
use silex_core::{CoreError, Result};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("silex-{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).map_err(|source| CoreError::Io {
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
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// 将任意官方主机 URL 重写为 `[镜像基址 + 原路径, 官方原 URL]` 的测试镜像路由器。
struct TestMirrorProvider {
    mirror_base: String,
}

impl MirrorProvider for TestMirrorProvider {
    fn resolve_candidates(&self, _kind: ResourceKind, official_url: &str) -> Result<Vec<String>> {
        let parsed = url::Url::parse(official_url).map_err(|err| CoreError::InvalidConfig {
            detail: err.to_string(),
        })?;
        let mirror_url = format!(
            "{}{}",
            self.mirror_base.trim_end_matches('/'),
            parsed.path()
        );
        Ok(vec![mirror_url, official_url.to_owned()])
    }
}

fn fast_downloader_config() -> DownloaderConfig {
    DownloaderConfig {
        max_concurrency: 2,
        max_retries: 1,
        initial_backoff: Duration::from_millis(5),
        max_backoff: Duration::from_millis(10),
        progress_min_interval: Duration::from_millis(50),
    }
}

#[tokio::test]
async fn authlib_injector_mirror_fallback_sha256_cache_and_jvm_args() -> Result<()> {
    let mirror_server = MockServer::start().await;
    let official_server = MockServer::start().await;

    let jar_bytes = b"PK\x03\x04fake-authlib-injector-1.2.5-jar-content";
    let jar_sha256 = hash_bytes(HashAlgorithm::Sha256, jar_bytes);
    let official_jar_url = format!(
        "{}/artifact/55/authlib-injector-1.2.5.jar",
        official_server.uri()
    );
    let official_latest_url = format!("{}/artifact/latest.json", official_server.uri());

    // 镜像源 latest.json 返回 500，触发自动回退官方源
    Mock::given(method("GET"))
        .and(path("/artifact/latest.json"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&mirror_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/artifact/latest.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "build_number": 55,
            "version": "1.2.5",
            "download_url": official_jar_url,
            "checksums": {
                "sha256": jar_sha256
            }
        })))
        .mount(&official_server)
        .await;

    // 镜像源 JAR 正常提供正确内容
    Mock::given(method("GET"))
        .and(path("/artifact/55/authlib-injector-1.2.5.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(jar_bytes.as_slice()))
        .mount(&mirror_server)
        .await;

    let guard = TempDirGuard::new("authlib-fallback")?;
    let paths = LauncherPaths::from_root(guard.path());
    let cache_dir = paths.authlib_injector_dir();
    let mirror = Arc::new(TestMirrorProvider {
        mirror_base: mirror_server.uri(),
    });
    let client = reqwest::Client::default();

    // 首次准备：经由回退拉取元数据并下载 JAR，完成 SHA-256 校验
    let first = ensure_authlib_injector_jar_from_url(AuthlibInjectorRequest {
        cache_dir: &cache_dir,
        official_latest_url: &official_latest_url,
        client: client.clone(),
        mirror: Arc::<TestMirrorProvider>::clone(&mirror),
        downloader_config: fast_downloader_config(),
        cancel: CancellationToken::new(),
        progress: None,
    })
    .await?;

    assert!(first.downloaded);
    assert_eq!(first.artifact.version, "1.2.5");
    assert!(first.jar_path.is_file());
    assert_eq!(
        fs::read(&first.jar_path).map_err(|source| CoreError::Io {
            path: first.jar_path.clone(),
            source,
        })?,
        jar_bytes
    );

    // 二次准备：本地 SHA-256 匹配应直接命中缓存跳过下载
    let second = ensure_authlib_injector_jar_from_url(AuthlibInjectorRequest {
        cache_dir: &cache_dir,
        official_latest_url: &official_latest_url,
        client,
        mirror,
        downloader_config: fast_downloader_config(),
        cancel: CancellationToken::new(),
        progress: None,
    })
    .await?;
    assert!(!second.downloaded);
    assert_eq!(second.jar_path, first.jar_path);

    // 验证与 Yggdrasil 账号摘要组合生成 JVM 注入参数
    let account = AccountSummary {
        record_id: Uuid::new_v4(),
        username: "InjectedPlayer".to_owned(),
        profile_uuid: Uuid::new_v4(),
        kind: AccountKind::Yggdrasil {
            api_root: "https://skin.example.invalid/api/yggdrasil/".to_owned(),
            prefetched_base64: Some("eyJtZXRhIjp7fX0=".to_owned()),
        },
        skin_url: None,
        token_expires_at: None,
        offline_skin_id: None,
        offline_skin_variant: None,
    };
    let spec =
        AuthlibInjectorSpec::from_account(&account, first.jar_path.clone()).ok_or_else(|| {
            CoreError::InvalidConfig {
                detail: "expected AuthlibInjectorSpec for Yggdrasil account".to_owned(),
            }
        })?;
    let jvm_args = spec.to_jvm_args();
    assert_eq!(
        jvm_args,
        vec![
            format!(
                "-javaagent:{}=https://skin.example.invalid/api/yggdrasil/",
                first.jar_path.display()
            ),
            "-Dauthlibinjector.yggdrasil.prefetched=eyJtZXRhIjp7fX0=".to_owned(),
        ]
    );
    Ok(())
}

#[tokio::test]
async fn authlib_injector_corrupted_mirror_falls_back_to_official_and_rejects_all_bad() -> Result<()>
{
    let mirror_server = MockServer::start().await;
    let official_server = MockServer::start().await;

    let valid_jar = b"PK\x03\x04valid-official-authlib-jar";
    let valid_sha256 = hash_bytes(HashAlgorithm::Sha256, valid_jar);
    let official_jar_url = format!(
        "{}/artifact/56/authlib-injector-1.2.6.jar",
        official_server.uri()
    );
    let official_latest_url = format!("{}/artifact/latest.json", official_server.uri());

    Mock::given(method("GET"))
        .and(path("/artifact/latest.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "build_number": 56,
            "version": "1.2.6",
            "download_url": official_jar_url,
            "checksums": { "sha256": valid_sha256 }
        })))
        .mount(&mirror_server)
        .await;

    // 1. 镜像源返回被篡改的 JAR（SHA-256 不匹配），官方源返回正确 JAR -> 应回退成功
    Mock::given(method("GET"))
        .and(path("/artifact/56/authlib-injector-1.2.6.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"corrupted-mirror-jar".as_slice()))
        .mount(&mirror_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/artifact/56/authlib-injector-1.2.6.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(valid_jar.as_slice()))
        .mount(&official_server)
        .await;

    let guard = TempDirGuard::new("authlib-corrupt-fallback")?;
    let cache_dir = LauncherPaths::from_root(guard.path()).authlib_injector_dir();
    let mirror = Arc::new(TestMirrorProvider {
        mirror_base: mirror_server.uri(),
    });
    let client = reqwest::Client::default();

    let prepared = ensure_authlib_injector_jar_from_url(AuthlibInjectorRequest {
        cache_dir: &cache_dir,
        official_latest_url: &official_latest_url,
        client: client.clone(),
        mirror: Arc::<TestMirrorProvider>::clone(&mirror),
        downloader_config: fast_downloader_config(),
        cancel: CancellationToken::new(),
        progress: None,
    })
    .await?;
    assert!(prepared.downloaded);
    assert_eq!(
        fs::read(&prepared.jar_path).map_err(|source| CoreError::Io {
            path: prepared.jar_path.clone(),
            source,
        })?,
        valid_jar
    );

    // 2. 若镜像与官方均返回 SHA-256 不匹配的载荷，必须拒绝并清理 .part，不落盘最终文件
    official_server.reset().await;
    Mock::given(method("GET"))
        .and(path("/artifact/56/authlib-injector-1.2.6.jar"))
        .respond_with(
            ResponseTemplate::new(200).set_body_bytes(b"corrupted-official-jar".as_slice()),
        )
        .mount(&official_server)
        .await;

    let guard2 = TempDirGuard::new("authlib-all-bad")?;
    let cache_dir2 = LauncherPaths::from_root(guard2.path()).authlib_injector_dir();
    let err = ensure_authlib_injector_jar_from_url(AuthlibInjectorRequest {
        cache_dir: &cache_dir2,
        official_latest_url: &official_latest_url,
        client,
        mirror,
        downloader_config: fast_downloader_config(),
        cancel: CancellationToken::new(),
        progress: None,
    })
    .await;

    assert!(matches!(err, Err(CoreError::HashMismatch { .. })));
    let target_jar = cache_dir2.join("authlib-injector.jar");
    assert!(!target_jar.exists());
    assert!(!part_file_path(&target_jar).exists());
    Ok(())
}

#[tokio::test]
async fn authlib_injector_cancels_during_latest_fetch_without_fallback() -> Result<()> {
    let server = MockServer::start().await;
    let latest_url = format!("{}/artifact/latest.json", server.uri());

    Mock::given(method("GET"))
        .and(path("/artifact/latest.json"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_secs(5))
                .set_body_string("{}"),
        )
        .mount(&server)
        .await;

    let guard = TempDirGuard::new("authlib-cancel")?;
    let cache_dir = guard.path();
    let jar_path = cache_dir.join(AUTHLIB_INJECTOR_JAR_FILENAME);
    fs::write(&jar_path, b"PK\x03\x04valid-cached-jar").map_err(|source| CoreError::Io {
        path: jar_path.clone(),
        source,
    })?;

    let mirror = Arc::new(TestMirrorProvider {
        mirror_base: server.uri(),
    });
    let cancel = CancellationToken::new();
    let trigger = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        trigger.cancel();
    });

    let err = ensure_authlib_injector_jar_from_url(AuthlibInjectorRequest {
        cache_dir,
        official_latest_url: &latest_url,
        client: reqwest::Client::default(),
        mirror,
        downloader_config: fast_downloader_config(),
        cancel,
        progress: None,
    })
    .await;

    assert!(matches!(err, Err(CoreError::Cancelled)));
    Ok(())
}

#[tokio::test]
async fn authlib_injector_oversized_latest_falls_back_to_valid_cache_and_rejects_corrupt()
-> Result<()> {
    let server = MockServer::start().await;
    let latest_url = format!("{}/artifact/latest.json", server.uri());
    let oversized = vec![b'a'; (16 * 1024 * 1024) + 1];

    Mock::given(method("GET"))
        .and(path("/artifact/latest.json"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(oversized))
        .mount(&server)
        .await;

    let mirror = Arc::new(TestMirrorProvider {
        mirror_base: server.uri(),
    });
    let client = reqwest::Client::default();

    // 1. 无缓存时，超过 16 MiB 上限应返回 Mirror 错误
    let empty_guard = TempDirGuard::new("authlib-oversize-empty")?;
    let err = ensure_authlib_injector_jar_from_url(AuthlibInjectorRequest {
        cache_dir: empty_guard.path(),
        official_latest_url: &latest_url,
        client: client.clone(),
        mirror: Arc::<TestMirrorProvider>::clone(&mirror),
        downloader_config: fast_downloader_config(),
        cancel: CancellationToken::new(),
        progress: None,
    })
    .await;
    assert!(matches!(err, Err(CoreError::Mirror { .. })));

    // 2. 有合法侧车与匹配 SHA-256 缓存时，应离线回退成功
    let sidecar_guard = TempDirGuard::new("authlib-fallback-sidecar")?;
    let jar_bytes = b"PK\x03\x04cached-sidecar-jar";
    let jar_sha = hash_bytes(HashAlgorithm::Sha256, jar_bytes);
    let jar_path = sidecar_guard.path().join(AUTHLIB_INJECTOR_JAR_FILENAME);
    let meta_path = sidecar_guard.path().join(AUTHLIB_INJECTOR_META_FILENAME);
    fs::write(&jar_path, jar_bytes).map_err(|source| CoreError::Io {
        path: jar_path.clone(),
        source,
    })?;
    let sidecar_json = serde_json::json!({
        "build_number": 77,
        "version": "1.2.7",
        "download_url": format!("{}/artifact/77/ai.jar", server.uri()),
        "checksums": { "sha256": jar_sha }
    })
    .to_string();
    fs::write(&meta_path, sidecar_json).map_err(|source| CoreError::Io {
        path: meta_path.clone(),
        source,
    })?;

    let with_sidecar = ensure_authlib_injector_jar_from_url(AuthlibInjectorRequest {
        cache_dir: sidecar_guard.path(),
        official_latest_url: &latest_url,
        client: client.clone(),
        mirror: Arc::<TestMirrorProvider>::clone(&mirror),
        downloader_config: fast_downloader_config(),
        cancel: CancellationToken::new(),
        progress: None,
    })
    .await?;
    assert!(!with_sidecar.downloaded);
    assert_eq!(with_sidecar.artifact.version, "1.2.7");
    assert_eq!(with_sidecar.artifact.checksums.sha256, jar_sha);

    // 3. 无侧车但有合法 ZIP 魔数缓存时，应回退并合成 "cached" 元数据
    let legacy_guard = TempDirGuard::new("authlib-fallback-nosidecar")?;
    let legacy_jar = legacy_guard.path().join(AUTHLIB_INJECTOR_JAR_FILENAME);
    fs::write(&legacy_jar, jar_bytes).map_err(|source| CoreError::Io {
        path: legacy_jar.clone(),
        source,
    })?;
    let without_sidecar = ensure_authlib_injector_jar_from_url(AuthlibInjectorRequest {
        cache_dir: legacy_guard.path(),
        official_latest_url: &latest_url,
        client: client.clone(),
        mirror: Arc::<TestMirrorProvider>::clone(&mirror),
        downloader_config: fast_downloader_config(),
        cancel: CancellationToken::new(),
        progress: None,
    })
    .await?;
    assert!(!without_sidecar.downloaded);
    assert_eq!(without_sidecar.artifact.version, "cached");
    assert_eq!(without_sidecar.artifact.checksums.sha256, jar_sha);

    // 4. 侧车 SHA-256 不匹配时，必须拒绝损坏缓存
    fs::write(&jar_path, b"PK\x03\x04tampered-jar").map_err(|source| CoreError::Io {
        path: jar_path.clone(),
        source,
    })?;
    let err_tampered = ensure_authlib_injector_jar_from_url(AuthlibInjectorRequest {
        cache_dir: sidecar_guard.path(),
        official_latest_url: &latest_url,
        client: client.clone(),
        mirror: Arc::<TestMirrorProvider>::clone(&mirror),
        downloader_config: fast_downloader_config(),
        cancel: CancellationToken::new(),
        progress: None,
    })
    .await;
    assert!(matches!(err_tampered, Err(CoreError::Mirror { .. })));

    // 5. 无侧车但非 ZIP 魔数时，必须拒绝损坏缓存
    let bad_magic_guard = TempDirGuard::new("authlib-bad-magic")?;
    let bad_jar = bad_magic_guard.path().join(AUTHLIB_INJECTOR_JAR_FILENAME);
    fs::write(&bad_jar, b"not-a-zip-file").map_err(|source| CoreError::Io {
        path: bad_jar.clone(),
        source,
    })?;
    let err_magic = ensure_authlib_injector_jar_from_url(AuthlibInjectorRequest {
        cache_dir: bad_magic_guard.path(),
        official_latest_url: &latest_url,
        client,
        mirror,
        downloader_config: fast_downloader_config(),
        cancel: CancellationToken::new(),
        progress: None,
    })
    .await;
    assert!(matches!(err_magic, Err(CoreError::Mirror { .. })));

    Ok(())
}
