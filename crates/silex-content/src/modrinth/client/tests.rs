#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use silex_core::net::{MirrorProvider, ResourceKind};
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use super::{CacheValidators, ConditionalResponse, ModrinthClient, ModrinthClientConfig};

#[derive(Default)]
struct MirrorFeedbackLog {
    successes: Mutex<Vec<(String, Duration)>>,
    failures: Mutex<Vec<(String, bool)>>,
}

struct StaticMirror {
    candidates: Vec<String>,
    feedback: Option<Arc<MirrorFeedbackLog>>,
}

impl StaticMirror {
    fn new(candidates: Vec<String>) -> Self {
        Self {
            candidates,
            feedback: None,
        }
    }

    fn with_feedback(candidates: Vec<String>, feedback: Arc<MirrorFeedbackLog>) -> Self {
        Self {
            candidates,
            feedback: Some(feedback),
        }
    }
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

    fn report_success(&self, candidate_url: &str, latency: Duration) {
        if let Some(log) = &self.feedback {
            log.successes
                .lock()
                .unwrap()
                .push((candidate_url.to_owned(), latency));
        }
    }

    fn report_failure(&self, candidate_url: &str, is_rate_limited: bool) {
        if let Some(log) = &self.feedback {
            log.failures
                .lock()
                .unwrap()
                .push((candidate_url.to_owned(), is_rate_limited));
        }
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

struct Always429 {
    calls: Arc<AtomicUsize>,
}

impl Respond for Always429 {
    fn respond(&self, _request: &Request) -> ResponseTemplate {
        self.calls.fetch_add(1, Ordering::SeqCst);
        ResponseTemplate::new(429).insert_header("Retry-After", "5")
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
        .with_mirror_provider(Arc::new(StaticMirror::new(vec![
            format!("{}/v2/project/sodium", mirror_srv.uri()),
            format!("{}/v2/project/sodium", official_srv.uri()),
        ])));
    let sodium = client_500
        .get_project("sodium", CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(sodium.slug, "sodium");

    // 404-on-mirror fallback
    let client_404 = ModrinthClient::with_config(reqwest::Client::new(), config)
        .with_mirror_provider(Arc::new(StaticMirror::new(vec![
            format!("{}/v2/project/iris", mirror_srv.uri()),
            format!("{}/v2/project/iris", official_srv.uri()),
        ])));
    let iris = client_404
        .get_project("iris", CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(iris.slug, "iris");
}

#[tokio::test]
async fn mirror_429_switches_immediately_to_official_and_reports_rate_limit() {
    let mirror_srv = MockServer::start().await;
    let official_srv = MockServer::start().await;
    let mirror_calls = Arc::new(AtomicUsize::new(0));
    let feedback = Arc::new(MirrorFeedbackLog::default());

    Mock::given(method("GET"))
        .and(path("/v2/project/sodium"))
        .respond_with(Always429 {
            calls: Arc::clone(&mirror_calls),
        })
        .mount(&mirror_srv)
        .await;

    Mock::given(method("GET"))
        .and(path("/v2/project/sodium"))
        .respond_with(ResponseTemplate::new(200).set_body_string(sample_project_json()))
        .mount(&official_srv)
        .await;

    let mirror_url = format!("{}/v2/project/sodium", mirror_srv.uri());
    let official_url = format!("{}/v2/project/sodium", official_srv.uri());

    let config = ModrinthClientConfig {
        base_url: format!("{}/v2", official_srv.uri()),
        max_retries: 3,
        initial_backoff: Duration::from_secs(2),
        max_backoff: Duration::from_secs(5),
        hedge_delay: Duration::from_millis(600),
        ..ModrinthClientConfig::default()
    };
    let client = ModrinthClient::with_config(reqwest::Client::new(), config).with_mirror_provider(
        Arc::new(StaticMirror::with_feedback(
            vec![mirror_url.clone(), official_url.clone()],
            Arc::clone(&feedback),
        )),
    );

    let started = Instant::now();
    let sodium = client
        .get_project("sodium", CancellationToken::new())
        .await
        .unwrap();
    let elapsed = started.elapsed();

    assert_eq!(sodium.slug, "sodium");
    assert_eq!(
        mirror_calls.load(Ordering::SeqCst),
        1,
        "镜像 429 不应在镜像上重试"
    );
    assert!(
        elapsed < Duration::from_millis(500),
        "镜像 429 应立刻切源而非等待退避，实际耗时: {elapsed:?}"
    );

    let failures = feedback.failures.lock().unwrap().clone();
    assert_eq!(failures, vec![(mirror_url, true)]);

    let successes = feedback.successes.lock().unwrap().clone();
    assert_eq!(successes.len(), 1);
    assert_eq!(successes[0].0, official_url);
}

#[tokio::test]
async fn single_candidate_still_retries_429() {
    let official_srv = MockServer::start().await;
    let calls = Arc::new(AtomicUsize::new(0));

    Mock::given(method("GET"))
        .and(path("/v2/project/sodium"))
        .respond_with(RetryOnce429 {
            calls: Arc::clone(&calls),
            body: sample_project_json(),
        })
        .mount(&official_srv)
        .await;

    let config = ModrinthClientConfig {
        base_url: format!("{}/v2", official_srv.uri()),
        max_retries: 2,
        initial_backoff: Duration::from_millis(10),
        max_backoff: Duration::from_millis(50),
        ..ModrinthClientConfig::default()
    };
    let client = ModrinthClient::with_config(reqwest::Client::new(), config);

    let sodium = client
        .get_project("sodium", CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(sodium.slug, "sodium");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn hedged_request_returns_fast_secondary_when_primary_is_slow() {
    let slow_primary = MockServer::start().await;
    let fast_secondary = MockServer::start().await;
    let feedback = Arc::new(MirrorFeedbackLog::default());

    Mock::given(method("GET"))
        .and(path("/v2/project/sodium"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(1500))
                .set_body_string(
                    r#"{"id":"SLOW0001","slug":"sodium-slow","title":"Sodium Slow","project_type":"mod"}"#,
                ),
        )
        .mount(&slow_primary)
        .await;

    Mock::given(method("GET"))
        .and(path("/v2/project/sodium"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(20))
                .set_body_string(sample_project_json()),
        )
        .mount(&fast_secondary)
        .await;

    let primary_url = format!("{}/v2/project/sodium", slow_primary.uri());
    let secondary_url = format!("{}/v2/project/sodium", fast_secondary.uri());

    let config = ModrinthClientConfig {
        base_url: format!("{}/v2", fast_secondary.uri()),
        hedge_delay: Duration::from_millis(100),
        request_timeout: Duration::from_secs(5),
        ..ModrinthClientConfig::default()
    };
    let client = ModrinthClient::with_config(reqwest::Client::new(), config).with_mirror_provider(
        Arc::new(StaticMirror::with_feedback(
            vec![primary_url, secondary_url.clone()],
            Arc::clone(&feedback),
        )),
    );

    let started = Instant::now();
    let project = client
        .get_project("sodium", CancellationToken::new())
        .await
        .unwrap();
    let elapsed = started.elapsed();

    assert_eq!(project.slug, "sodium");
    assert!(
        elapsed < Duration::from_millis(800),
        "对冲竞速应远快于慢主源的 1.5s，实际耗时: {elapsed:?}"
    );

    let successes = feedback.successes.lock().unwrap().clone();
    assert_eq!(successes.len(), 1);
    assert_eq!(successes[0].0, secondary_url);
}

#[tokio::test]
async fn conditional_request_extracts_validators_and_handles_304_not_modified() {
    let srv = MockServer::start().await;
    let initial_etag = r#"W/"abc123""#;
    let initial_last_modified = "Sun, 27 Dec 2026 12:00:00 GMT";
    let refreshed_etag = r#"W/"abc123-refreshed""#;

    // 首次请求返回 200 OK + ETag + Last-Modified
    Mock::given(method("GET"))
        .and(path("/v2/project/sodium"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("ETag", initial_etag)
                .insert_header("Last-Modified", initial_last_modified)
                .set_body_string(sample_project_json()),
        )
        .up_to_n_times(1)
        .mount(&srv)
        .await;

    // 携带验证器的二次请求返回 304 Not Modified（无 body）
    Mock::given(method("GET"))
        .and(path("/v2/project/sodium"))
        .and(header("If-None-Match", initial_etag))
        .respond_with(move |req: &Request| {
            let ims = req
                .headers
                .get("if-modified-since")
                .and_then(|v| v.to_str().ok());
            assert_eq!(ims, Some(initial_last_modified));
            ResponseTemplate::new(304)
                .insert_header("ETag", refreshed_etag)
                .insert_header("Last-Modified", initial_last_modified)
        })
        .expect(1)
        .mount(&srv)
        .await;

    let config = ModrinthClientConfig {
        base_url: format!("{}/v2", srv.uri()),
        ..ModrinthClientConfig::default()
    };
    let client = ModrinthClient::with_config(reqwest::Client::new(), config);

    let first = client
        .get_project_conditional("sodium", None, CancellationToken::new())
        .await
        .unwrap();

    let validators = match first {
        ConditionalResponse::Modified {
            value,
            etag,
            last_modified,
        } => {
            assert_eq!(value.slug, "sodium");
            assert_eq!(etag.as_deref(), Some(initial_etag));
            assert_eq!(last_modified.as_deref(), Some(initial_last_modified));
            CacheValidators {
                etag,
                last_modified,
            }
        }
        ConditionalResponse::NotModified { .. } => {
            panic!("first request without validators must return Modified");
        }
    };

    let second = client
        .get_project_conditional("sodium", Some(&validators), CancellationToken::new())
        .await
        .unwrap();

    assert_eq!(
        second,
        ConditionalResponse::NotModified {
            etag: Some(refreshed_etag.to_owned()),
            last_modified: Some(initial_last_modified.to_owned()),
        }
    );
}

#[tokio::test]
async fn hedged_conditional_request_treats_304_as_winner() {
    let slow_primary = MockServer::start().await;
    let fast_secondary = MockServer::start().await;
    let feedback = Arc::new(MirrorFeedbackLog::default());
    let etag = r#""v1-etag""#;

    Mock::given(method("GET"))
        .and(path("/v2/project/sodium"))
        .and(header("If-None-Match", etag))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(1500))
                .set_body_string(sample_project_json()),
        )
        .mount(&slow_primary)
        .await;

    Mock::given(method("GET"))
        .and(path("/v2/project/sodium"))
        .and(header("If-None-Match", etag))
        .respond_with(
            ResponseTemplate::new(304)
                .set_delay(Duration::from_millis(20))
                .insert_header("ETag", etag),
        )
        .mount(&fast_secondary)
        .await;

    let primary_url = format!("{}/v2/project/sodium", slow_primary.uri());
    let secondary_url = format!("{}/v2/project/sodium", fast_secondary.uri());

    let config = ModrinthClientConfig {
        base_url: format!("{}/v2", fast_secondary.uri()),
        hedge_delay: Duration::from_millis(100),
        request_timeout: Duration::from_secs(5),
        ..ModrinthClientConfig::default()
    };
    let client = ModrinthClient::with_config(reqwest::Client::new(), config).with_mirror_provider(
        Arc::new(StaticMirror::with_feedback(
            vec![primary_url, secondary_url.clone()],
            Arc::clone(&feedback),
        )),
    );

    let validators = CacheValidators {
        etag: Some(etag.to_owned()),
        last_modified: None,
    };
    let started = Instant::now();
    let resp = client
        .get_project_conditional("sodium", Some(&validators), CancellationToken::new())
        .await
        .unwrap();
    let elapsed = started.elapsed();

    assert_eq!(
        resp,
        ConditionalResponse::NotModified {
            etag: Some(etag.to_owned()),
            last_modified: None,
        }
    );
    assert!(
        elapsed < Duration::from_millis(800),
        "对冲竞速中 304 胜出应远快于慢主源，实际耗时: {elapsed:?}"
    );

    let successes = feedback.successes.lock().unwrap().clone();
    assert_eq!(successes.len(), 1);
    assert_eq!(successes[0].0, secondary_url);
}
