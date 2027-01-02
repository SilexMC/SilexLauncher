use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

struct RecordingMirrorProvider {
    candidates: Vec<String>,
    resolve_calls: AtomicUsize,
    failures: Mutex<Vec<(String, bool)>>,
    successes: Mutex<Vec<String>>,
}

impl RecordingMirrorProvider {
    fn new(candidates: Vec<String>) -> Self {
        Self {
            candidates,
            resolve_calls: AtomicUsize::new(0),
            failures: Mutex::new(Vec::new()),
            successes: Mutex::new(Vec::new()),
        }
    }

    fn resolve_calls(&self) -> usize {
        self.resolve_calls.load(Ordering::SeqCst)
    }

    fn failures(&self) -> Vec<(String, bool)> {
        self.failures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn successes(&self) -> Vec<String> {
        self.successes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl MirrorProvider for RecordingMirrorProvider {
    fn resolve_candidates(&self, _kind: ResourceKind, _official_url: &str) -> Result<Vec<String>> {
        self.resolve_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.candidates.clone())
    }

    fn report_success(&self, candidate_url: &str, _latency: Duration) {
        self.successes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(candidate_url.to_owned());
    }

    fn report_failure(&self, candidate_url: &str, is_rate_limited: bool) {
        self.failures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((candidate_url.to_owned(), is_rate_limited));
    }
}

#[test]
fn fetch_backoff_duration_scales_exponentially_and_caps_at_max() {
    assert_eq!(
        fetch_backoff_duration(DEFAULT_FETCH_INITIAL_BACKOFF, DEFAULT_FETCH_MAX_BACKOFF, 0),
        Duration::from_millis(200)
    );
    assert_eq!(
        fetch_backoff_duration(DEFAULT_FETCH_INITIAL_BACKOFF, DEFAULT_FETCH_MAX_BACKOFF, 1),
        Duration::from_millis(400)
    );
    assert_eq!(
        fetch_backoff_duration(DEFAULT_FETCH_INITIAL_BACKOFF, DEFAULT_FETCH_MAX_BACKOFF, 2),
        Duration::from_millis(800)
    );
    assert_eq!(
        fetch_backoff_duration(DEFAULT_FETCH_INITIAL_BACKOFF, DEFAULT_FETCH_MAX_BACKOFF, 3),
        Duration::from_millis(1600)
    );
    assert_eq!(
        fetch_backoff_duration(DEFAULT_FETCH_INITIAL_BACKOFF, DEFAULT_FETCH_MAX_BACKOFF, 4),
        Duration::from_secs(3)
    );
    assert_eq!(
        fetch_backoff_duration(DEFAULT_FETCH_INITIAL_BACKOFF, DEFAULT_FETCH_MAX_BACKOFF, 20),
        Duration::from_secs(3)
    );
}

#[tokio::test]
async fn not_found_404_falls_back_without_reporting_mirror_failure() -> TestResult {
    let mirror_server = MockServer::start().await;
    let official_server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/manifest.json"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&mirror_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/manifest.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string("official-ok"))
        .mount(&official_server)
        .await;

    let mirror_url = format!("{}/manifest.json", mirror_server.uri());
    let official_url = format!("{}/manifest.json", official_server.uri());
    let provider = RecordingMirrorProvider::new(vec![mirror_url, official_url.clone()]);
    let client = reqwest::Client::builder().no_proxy().build()?;
    let cancel = CancellationToken::new();

    let body = fetch_text_with_mirror_limited(
        &client,
        &provider,
        ResourceKind::VersionMetadata,
        &official_url,
        DEFAULT_MAX_TEXT_RESPONSE_BYTES,
        &cancel,
    )
    .await?;

    assert_eq!(body, "official-ok");
    assert_eq!(provider.resolve_calls(), 1);
    assert!(provider.failures().is_empty());
    assert_eq!(provider.successes(), vec![official_url]);
    Ok(())
}

#[tokio::test]
async fn transient_errors_retry_across_rounds_and_report_rate_limit_flag() -> TestResult {
    let mirror_server = MockServer::start().await;
    let official_server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/meta.json"))
        .respond_with(ResponseTemplate::new(429))
        .mount(&mirror_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/meta.json"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .mount(&official_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/meta.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string("recovered"))
        .mount(&official_server)
        .await;

    let mirror_url = format!("{}/meta.json", mirror_server.uri());
    let official_url = format!("{}/meta.json", official_server.uri());
    let provider = RecordingMirrorProvider::new(vec![mirror_url.clone(), official_url.clone()]);
    let client = reqwest::Client::builder().no_proxy().build()?;
    let cancel = CancellationToken::new();

    let body = fetch_text_with_options(
        &client,
        &provider,
        ResourceKind::VersionMetadata,
        &official_url,
        FetchRetryOptions {
            max_bytes: DEFAULT_MAX_TEXT_RESPONSE_BYTES,
            max_retries: DEFAULT_FETCH_MAX_RETRIES,
            initial_backoff: Duration::from_millis(5),
            max_backoff: Duration::from_millis(20),
        },
        &cancel,
    )
    .await?;

    assert_eq!(body, "recovered");
    assert_eq!(provider.resolve_calls(), 2);
    assert_eq!(
        provider.failures(),
        vec![
            (mirror_url.clone(), true),
            (official_url.clone(), false),
            (mirror_url, true),
        ]
    );
    assert_eq!(provider.successes(), vec![official_url]);
    Ok(())
}

#[tokio::test]
async fn exhausted_retries_return_mirror_error_after_three_rounds() -> TestResult {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/always-fail.json"))
        .respond_with(ResponseTemplate::new(502))
        .mount(&server)
        .await;

    let url = format!("{}/always-fail.json", server.uri());
    let provider = RecordingMirrorProvider::new(vec![url.clone()]);
    let client = reqwest::Client::builder().no_proxy().build()?;
    let cancel = CancellationToken::new();

    let err = fetch_text_with_options(
        &client,
        &provider,
        ResourceKind::VersionMetadata,
        &url,
        FetchRetryOptions {
            max_bytes: DEFAULT_MAX_TEXT_RESPONSE_BYTES,
            max_retries: DEFAULT_FETCH_MAX_RETRIES,
            initial_backoff: Duration::from_millis(5),
            max_backoff: Duration::from_millis(20),
        },
        &cancel,
    )
    .await;

    assert!(matches!(err, Err(CoreError::Mirror { .. })));
    assert_eq!(provider.resolve_calls(), DEFAULT_FETCH_MAX_RETRIES + 1);
    assert_eq!(
        provider.failures(),
        vec![(url.clone(), false), (url.clone(), false), (url, false)]
    );
    Ok(())
}

#[tokio::test]
async fn cancel_token_aborts_during_retry_backoff() -> TestResult {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/backoff.json"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    let url = format!("{}/backoff.json", server.uri());
    let provider = RecordingMirrorProvider::new(vec![url.clone()]);
    let client = reqwest::Client::builder().no_proxy().build()?;
    let cancel = CancellationToken::new();
    let cancel_trigger = cancel.clone();

    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        cancel_trigger.cancel();
    });

    let err = fetch_text_with_options(
        &client,
        &provider,
        ResourceKind::VersionMetadata,
        &url,
        FetchRetryOptions {
            max_bytes: DEFAULT_MAX_TEXT_RESPONSE_BYTES,
            max_retries: DEFAULT_FETCH_MAX_RETRIES,
            initial_backoff: Duration::from_secs(5),
            max_backoff: Duration::from_secs(10),
        },
        &cancel,
    )
    .await;

    assert!(matches!(err, Err(CoreError::Cancelled)));
    assert_eq!(provider.resolve_calls(), 1);
    Ok(())
}
