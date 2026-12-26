#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use silex_core::net::{MirrorProvider, ResourceKind};
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use super::{ModrinthClient, ModrinthClientConfig};

struct StaticMirror {
    candidates: Vec<String>,
}

impl MirrorProvider for StaticMirror {
    fn resolve_candidates(
        &self,
        kind: ResourceKind,
        _official_url: &str,
    ) -> silex_core::Result<Vec<String>> {
        assert_eq!(kind, ResourceKind::CommunityApi);
        Ok(self.candidates.clone())
    }
}

struct RetryOnce429 {
    calls: Arc<AtomicUsize>,
    body: String,
}

impl Respond for RetryOnce429 {
    fn respond(&self, _request: &Request) -> ResponseTemplate {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            ResponseTemplate::new(429).insert_header("Retry-After", "0")
        } else {
            ResponseTemplate::new(200).set_body_string(self.body.clone())
        }
    }
}

fn sample_project_json() -> String {
    r#"{"id":"AANobbMI","slug":"sodium","title":"Sodium","project_type":"mod"}"#.to_owned()
}

#[tokio::test]
async fn falls_back_from_mirror_500_and_404_to_official() {
    let mirror_srv = MockServer::start().await;
    let official_srv = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/v2/project/sodium"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&mirror_srv)
        .await;

    Mock::given(method("GET"))
        .and(path("/v2/project/iris"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&mirror_srv)
        .await;

    Mock::given(method("GET"))
        .and(path("/v2/project/sodium"))
        .respond_with(ResponseTemplate::new(200).set_body_string(sample_project_json()))
        .mount(&official_srv)
        .await;

    Mock::given(method("GET"))
        .and(path("/v2/project/iris"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"id":"YL57xq9U","slug":"iris","title":"Iris","project_type":"mod"}"#,
        ))
        .mount(&official_srv)
        .await;

    let config = ModrinthClientConfig {
        base_url: format!("{}/v2", official_srv.uri()),
        max_retries: 2,
        initial_backoff: Duration::from_millis(10),
        max_backoff: Duration::from_millis(50),
        ..ModrinthClientConfig::default()
    };

    // 500 fallback
    let client_500 = ModrinthClient::with_config(reqwest::Client::new(), config.clone())
        .with_mirror_provider(Arc::new(StaticMirror {
            candidates: vec![
                format!("{}/v2/project/sodium", mirror_srv.uri()),
                format!("{}/v2/project/sodium", official_srv.uri()),
            ],
        }));
    let sodium = client_500
        .get_project("sodium", CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(sodium.slug, "sodium");

    // 404-on-mirror fallback
    let client_404 = ModrinthClient::with_config(reqwest::Client::new(), config)
        .with_mirror_provider(Arc::new(StaticMirror {
            candidates: vec![
                format!("{}/v2/project/iris", mirror_srv.uri()),
                format!("{}/v2/project/iris", official_srv.uri()),
            ],
        }));
    let iris = client_404
        .get_project("iris", CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(iris.slug, "iris");
}

#[tokio::test]
async fn preserves_429_retry_on_mirror() {
    let mirror_srv = MockServer::start().await;
    let official_srv = MockServer::start().await;
    let calls = Arc::new(AtomicUsize::new(0));

    Mock::given(method("GET"))
        .and(path("/v2/project/sodium"))
        .respond_with(RetryOnce429 {
            calls: Arc::clone(&calls),
            body: sample_project_json(),
        })
        .mount(&mirror_srv)
        .await;

    let config = ModrinthClientConfig {
        base_url: format!("{}/v2", official_srv.uri()),
        max_retries: 2,
        initial_backoff: Duration::from_millis(10),
        max_backoff: Duration::from_millis(50),
        ..ModrinthClientConfig::default()
    };
    let client = ModrinthClient::with_config(reqwest::Client::new(), config).with_mirror_provider(
        Arc::new(StaticMirror {
            candidates: vec![
                format!("{}/v2/project/sodium", mirror_srv.uri()),
                format!("{}/v2/project/sodium", official_srv.uri()),
            ],
        }),
    );

    let sodium = client
        .get_project("sodium", CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(sodium.slug, "sodium");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}
