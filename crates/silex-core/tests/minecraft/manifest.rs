//! `version_manifest_v2.json` 镜像拉取、回退与缓存集成测试（基于 `wiremock`）。

use std::fs;
use std::path::PathBuf;

use silex_core::config::ProxyConfig;
use silex_core::error::{CoreError, Result};
use silex_core::minecraft::{
    VersionManifest, VersionType, fetch_version_manifest_from_url,
    fetch_version_manifest_from_url_with_cancel, fetch_version_manifest_with_cache,
    fetch_version_manifest_with_cache_and_cancel, fetch_version_metadata_with_cancel,
};
use silex_core::net::{MirrorProvider, ResourceKind, build_http_client_for_proxy};
use silex_core::platform::net::DEFAULT_MAX_TEXT_RESPONSE_BYTES;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TEST_MANIFEST_BODY: &str = r#"{
    "latest": { "release": "1.21.4", "snapshot": "25w02a" },
    "versions": [
        {
            "id": "1.21.4",
            "type": "release",
            "url": "https://piston-meta.mojang.com/v1/packages/rel/1.21.4.json",
            "time": "2024-12-03T10:12:57+00:00",
            "releaseTime": "2024-12-03T10:12:57+00:00",
            "sha1": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "complianceLevel": 1
        },
        {
            "id": "1.8.9",
            "type": "release",
            "url": "https://piston-meta.mojang.com/v1/packages/old/1.8.9.json",
            "time": "2015-12-09T00:00:00+00:00",
            "releaseTime": "2015-12-09T00:00:00+00:00"
        }
    ]
}"#;

/// 测试用固定候选源镜像路由器。
struct StaticMirrorProvider {
    candidates: Vec<String>,
}

impl MirrorProvider for StaticMirrorProvider {
    fn resolve_candidates(&self, _kind: ResourceKind, _official_url: &str) -> Result<Vec<String>> {
        Ok(self.candidates.clone())
    }
}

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
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn falls_back_to_official_when_mirror_returns_500() -> Result<()> {
    let mirror_server = MockServer::start().await;
    let official_server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/mc/game/version_manifest_v2.json"))
        .respond_with(ResponseTemplate::new(500))
        .expect(1)
        .mount(&mirror_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/mc/game/version_manifest_v2.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(TEST_MANIFEST_BODY))
        .expect(1)
        .mount(&official_server)
        .await;

    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let official_url = format!("{}/mc/game/version_manifest_v2.json", official_server.uri());
    let mirror = StaticMirrorProvider {
        candidates: vec![
            format!("{}/mc/game/version_manifest_v2.json", mirror_server.uri()),
            official_url.clone(),
        ],
    };

    let manifest = fetch_version_manifest_from_url(&client, &mirror, &official_url).await?;
    assert_eq!(manifest.latest.release, "1.21.4");
    assert_eq!(manifest.filter_by_type(VersionType::Release).len(), 2);
    Ok(())
}

#[tokio::test]
async fn writes_cache_on_success_and_falls_back_to_cache_when_offline() -> Result<()> {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/mc/game/version_manifest_v2.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(TEST_MANIFEST_BODY))
        .expect(1)
        .mount(&server)
        .await;

    let guard = TempDirGuard::new("manifest-online-cache")?;
    let cache_path = guard.0.join("version_manifest_v2.json");
    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let url = format!("{}/mc/game/version_manifest_v2.json", server.uri());
    let mirror = StaticMirrorProvider {
        candidates: vec![url.clone()],
    };

    let online = fetch_version_manifest_with_cache(&client, &mirror, &url, &cache_path).await?;
    assert!(cache_path.is_file());
    assert_eq!(VersionManifest::load_from_file(&cache_path)?, online);

    // 模拟全部远端返回 503，应自动回退读取本地缓存。
    let down_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/mc/game/version_manifest_v2.json"))
        .respond_with(ResponseTemplate::new(503))
        .expect(1)
        .mount(&down_server)
        .await;

    let down_url = format!("{}/mc/game/version_manifest_v2.json", down_server.uri());
    let down_mirror = StaticMirrorProvider {
        candidates: vec![down_url.clone()],
    };
    let cached =
        fetch_version_manifest_with_cache(&client, &down_mirror, &down_url, &cache_path).await?;
    assert_eq!(cached, online);
    Ok(())
}

#[tokio::test]
async fn returns_mirror_error_when_all_candidates_fail() -> Result<()> {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/mc/game/version_manifest_v2.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string("{not valid json"))
        .expect(1)
        .mount(&server)
        .await;

    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let url = format!("{}/mc/game/version_manifest_v2.json", server.uri());
    let mirror = StaticMirrorProvider {
        candidates: vec![url.clone()],
    };

    let err = fetch_version_manifest_from_url(&client, &mirror, &url).await;
    assert!(matches!(err, Err(CoreError::Mirror { .. })));
    Ok(())
}

#[tokio::test]
async fn propagates_cancellation_without_falling_back_to_cache() -> Result<()> {
    let guard = TempDirGuard::new("manifest-cancel-cache")?;
    let cache_path = guard.0.join("version_manifest_v2.json");
    VersionManifest::from_json_str(TEST_MANIFEST_BODY)?.save_to_file(&cache_path)?;

    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let url = "http://127.0.0.1:9/mc/game/version_manifest_v2.json";
    let mirror = StaticMirrorProvider {
        candidates: vec![url.to_owned()],
    };
    let cancel = CancellationToken::new();
    cancel.cancel();

    let err_manifest =
        fetch_version_manifest_from_url_with_cancel(&client, &mirror, url, &cancel).await;
    assert!(matches!(err_manifest, Err(CoreError::Cancelled)));

    let err_cache =
        fetch_version_manifest_with_cache_and_cancel(&client, &mirror, url, &cache_path, &cancel)
            .await;
    assert!(matches!(err_cache, Err(CoreError::Cancelled)));

    let err_meta = fetch_version_metadata_with_cancel(&client, &mirror, url, &cancel).await;
    assert!(matches!(err_meta, Err(CoreError::Cancelled)));
    Ok(())
}

#[tokio::test]
async fn rejects_oversized_manifest_and_version_metadata_responses() -> Result<()> {
    let server = MockServer::start().await;
    let oversized_len = (DEFAULT_MAX_TEXT_RESPONSE_BYTES as usize).saturating_add(1);
    let oversized_body = vec![b' '; oversized_len];

    Mock::given(method("GET"))
        .and(path("/mc/game/version_manifest_v2.json"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(oversized_body.clone()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/packages/rel/1.21.4.json"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(oversized_body))
        .expect(1)
        .mount(&server)
        .await;

    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let manifest_url = format!("{}/mc/game/version_manifest_v2.json", server.uri());
    let manifest_mirror = StaticMirrorProvider {
        candidates: vec![manifest_url.clone()],
    };
    let manifest_err = fetch_version_manifest_from_url_with_cancel(
        &client,
        &manifest_mirror,
        &manifest_url,
        &CancellationToken::new(),
    )
    .await;
    assert!(matches!(manifest_err, Err(CoreError::Mirror { .. })));

    let meta_url = format!("{}/v1/packages/rel/1.21.4.json", server.uri());
    let meta_mirror = StaticMirrorProvider {
        candidates: vec![meta_url.clone()],
    };
    let meta_err = fetch_version_metadata_with_cancel(
        &client,
        &meta_mirror,
        &meta_url,
        &CancellationToken::new(),
    )
    .await;
    assert!(matches!(meta_err, Err(CoreError::Mirror { .. })));
    Ok(())
}
