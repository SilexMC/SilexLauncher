//! Modrinth v2 API 客户端功能测试：分面查询、搜索反序列化、项目详情、版本列表与哈希反查。

use std::time::Duration;

use silex_content::error::ContentError;
use silex_content::modrinth::{
    HashAlgorithmKind, LatestVersionsRequest, ListVersionsQuery, ModrinthClient,
    ModrinthClientConfig, ProjectType, SearchQuery, SearchSort, strip_versions_changelog,
};
use silex_content::store::ResourceKind;
use silex_core::net::{HttpClientOptions, build_http_client};
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn make_client(base_url: &str) -> ModrinthClient {
    let http = build_http_client(&HttpClientOptions::default()).unwrap();
    ModrinthClient::with_config(
        http,
        ModrinthClientConfig {
            base_url: base_url.to_owned(),
            max_retries: 2,
            initial_backoff: Duration::from_millis(10),
            max_backoff: Duration::from_millis(50),
            max_response_bytes: 1024 * 1024,
            ..ModrinthClientConfig::default()
        },
    )
}

#[test]
fn facets_and_limit_are_built_correctly() {
    let query = SearchQuery {
        query: Some("sodium".to_owned()),
        project_type: Some(ProjectType::Mod),
        game_versions: vec!["1.20.1".to_owned(), " 1.21.1 ".to_owned(), String::new()],
        loaders: vec!["Fabric".to_owned(), "neoforge".to_owned()],
        categories: vec!["optimization".to_owned()],
        extra_facets: vec![vec!["license:MIT".to_owned()]],
        index: SearchSort::Downloads,
        offset: 20,
        limit: 500,
    };

    assert_eq!(query.effective_limit(), 100);
    assert_eq!(
        query.build_facets(),
        vec![
            vec!["project_type:mod".to_owned()],
            vec!["versions:1.20.1".to_owned(), "versions:1.21.1".to_owned()],
            vec![
                "categories:fabric".to_owned(),
                "categories:neoforge".to_owned()
            ],
            vec!["categories:optimization".to_owned()],
            vec!["license:MIT".to_owned()],
        ]
    );
    assert_eq!(
        ProjectType::DataPack.to_resource_kind(),
        Some(ResourceKind::DataPack)
    );
    assert_eq!(ProjectType::Modpack.to_resource_kind(), None);
}

#[tokio::test]
async fn search_deserializes_all_five_project_types_and_sends_user_agent() {
    let server = MockServer::start().await;
    let body = serde_json::json!({
        "hits": [
            { "project_id": "p1", "slug": "mod-a", "project_type": "mod", "title": "Mod A", "description": "d1", "author": "a1", "downloads": 10 },
            { "project_id": "p2", "slug": "pack-b", "project_type": "modpack", "title": "Pack B", "description": "d2", "author": "a2", "downloads": 20 },
            { "project_id": "p3", "slug": "rp-c", "project_type": "resourcepack", "title": "RP C", "description": "d3", "author": "a3", "downloads": 30 },
            { "project_id": "p4", "slug": "sh-d", "project_type": "shader", "title": "SH D", "description": "d4", "author": "a4", "downloads": 40 },
            { "project_id": "p5", "slug": "dp-e", "project_type": "datapack", "title": "DP E", "description": "d5", "author": "a5", "downloads": 50 }
        ],
        "offset": 0,
        "limit": 20,
        "total_hits": 5
    });

    Mock::given(method("GET"))
        .and(path("/search"))
        .and(query_param("query", "test"))
        .and(query_param("index", "downloads"))
        .and(query_param("limit", "20"))
        .and(header(
            "user-agent",
            silex_core::net::default_user_agent().as_str(),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(&server)
        .await;

    let client = make_client(&server.uri());
    let res = client
        .search(
            &SearchQuery {
                query: Some("test".to_owned()),
                index: SearchSort::Downloads,
                ..SearchQuery::default()
            },
            CancellationToken::new(),
        )
        .await
        .unwrap();

    assert_eq!(res.total_hits, 5);
    assert_eq!(res.hits[0].project_type, Some(ProjectType::Mod));
    assert_eq!(res.hits[1].project_type, Some(ProjectType::Modpack));
    assert_eq!(res.hits[2].project_type, Some(ProjectType::ResourcePack));
    assert_eq!(res.hits[3].project_type, Some(ProjectType::Shader));
    assert_eq!(res.hits[4].project_type, Some(ProjectType::DataPack));
}

#[tokio::test]
async fn project_detail_and_version_filtering_work() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/project/sodium"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "AANobbMI",
            "slug": "sodium",
            "project_type": "mod",
            "title": "Sodium",
            "description": "Fast renderer",
            "body": "# Sodium",
            "loaders": ["fabric"],
            "game_versions": ["1.20.1"]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/project/AANobbMI/version"))
        .and(query_param("loaders", r#"["fabric"]"#))
        .and(query_param("game_versions", r#"["1.20.1"]"#))
        .and(query_param("featured", "true"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!([{
                "id": "ver1",
                "project_id": "AANobbMI",
                "name": "Sodium 0.5",
                "version_number": "0.5.0",
                "version_type": "release",
                "loaders": ["fabric"],
                "game_versions": ["1.20.1"],
                "featured": true,
                "files": [{
                    "hashes": { "sha512": "a".repeat(128), "sha1": "b".repeat(40) },
                    "url": "https://cdn.example/sodium.jar",
                    "filename": "sodium-0.5.0.jar",
                    "primary": true,
                    "size": 1234
                }]
            }])),
        )
        .mount(&server)
        .await;

    let client = make_client(&server.uri());
    let detail = client
        .get_project("sodium", CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(detail.id, "AANobbMI");

    let versions = client
        .list_project_versions(
            "AANobbMI",
            &ListVersionsQuery {
                loaders: vec!["fabric".to_owned()],
                game_versions: vec!["1.20.1".to_owned()],
                featured: Some(true),
                include_changelog: None,
            },
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(
        versions[0].primary_file().unwrap().filename,
        "sodium-0.5.0.jar"
    );
}

#[tokio::test]
async fn hash_lookups_normalize_case_and_handle_404() {
    let server = MockServer::start().await;
    let hash_lower = "a".repeat(128);
    let hash_upper = "A".repeat(128);
    let missing_hash = "c".repeat(128);

    Mock::given(method("GET"))
        .and(path(format!("/version_file/{hash_lower}")))
        .and(query_param("algorithm", "sha512"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "v1",
            "project_id": "p1",
            "name": "v1",
            "version_number": "1.0.0",
            "files": []
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path(format!("/version_file/{missing_hash}")))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/version_files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            hash_upper.clone(): {
                "id": "v1",
                "project_id": "p1",
                "name": "v1",
                "version_number": "1.0.0",
                "files": []
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/version_files/update"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            hash_upper.clone(): {
                "id": "v2",
                "project_id": "p1",
                "name": "v2",
                "version_number": "2.0.0",
                "files": []
            }
        })))
        .mount(&server)
        .await;

    let client = make_client(&server.uri());
    let hit = client
        .get_version_by_hash(
            &hash_upper,
            HashAlgorithmKind::Sha512,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(hit.unwrap().id, "v1");

    let miss = client
        .get_version_by_hash(
            &missing_hash,
            HashAlgorithmKind::Sha512,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(miss.is_none());

    let bulk = client
        .get_versions_by_hashes(
            std::slice::from_ref(&hash_upper),
            HashAlgorithmKind::Sha512,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(bulk.get(&hash_lower).unwrap().id, "v1");

    let updated = client
        .get_latest_versions_by_hashes(
            &LatestVersionsRequest {
                hashes: vec![hash_upper],
                algorithm: HashAlgorithmKind::Sha512,
                loaders: vec!["fabric".to_owned()],
                game_versions: vec!["1.20.1".to_owned()],
            },
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(updated.get(&hash_lower).unwrap().id, "v2");
}

#[tokio::test]
async fn retries_on_429_and_5xx_then_succeeds() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/project/flaky"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("x-ratelimit-reset", "0")
                .insert_header("retry-after", "0"),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/project/flaky"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/project/flaky"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "flaky",
            "slug": "flaky",
            "title": "Flaky Mod"
        })))
        .mount(&server)
        .await;

    let client = make_client(&server.uri());
    let detail = client
        .get_project("flaky", CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(detail.title, "Flaky Mod");
}

#[tokio::test]
async fn rejects_invalid_tokens_and_respects_cancellation() {
    let server = MockServer::start().await;
    let client = make_client(&server.uri());

    let err = client
        .get_project("../etc/passwd", CancellationToken::new())
        .await
        .unwrap_err();
    assert!(matches!(err, ContentError::InvalidMetadata { .. }));

    let cancel = CancellationToken::new();
    cancel.cancel();
    let cancelled = client.get_project("sodium", cancel).await.unwrap_err();
    assert!(cancelled.is_cancelled());
}

#[tokio::test]
async fn list_project_versions_passes_include_changelog_false_and_strips_changelog() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/project/AANobbMI/version"))
        .and(query_param("include_changelog", "false"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!([{
                "id": "ver_no_cl",
                "project_id": "AANobbMI",
                "name": "Sodium 0.6",
                "version_number": "0.6.0",
                "changelog": "mirror ignored include_changelog=false",
                "version_type": "release",
                "loaders": ["fabric"],
                "game_versions": ["1.21.1"],
                "featured": false,
                "files": []
            }])),
        )
        .mount(&server)
        .await;

    let client = make_client(&server.uri());
    let mut versions = client
        .list_project_versions(
            "AANobbMI",
            &ListVersionsQuery::without_changelog(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(versions.len(), 1);
    assert!(versions[0].changelog.is_some());

    strip_versions_changelog(&mut versions);
    assert_eq!(versions[0].changelog, None);
}
