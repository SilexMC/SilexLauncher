//! `net::client` 内部脱敏单元测试（随 `net::client` 通过 `#[path]` 挂载）。

use super::{build_http_client_for_proxy, redact_proxy_url, validate_proxy_url};
use crate::error::CoreError;
use crate::net::policy::ProxyConfig;

#[test]
fn proxy_url_errors_never_leak_credentials() -> crate::error::Result<()> {
    assert_eq!(
        redact_proxy_url("http://127.0.0.1:7890"),
        "http://127.0.0.1:7890"
    );
    assert_eq!(
        redact_proxy_url("http://alice:s3cr3t@127.0.0.1:7890"),
        "http://[REDACTED]@127.0.0.1:7890"
    );
    assert_eq!(
        redact_proxy_url("http://alice:p@ssw0rd@127.0.0.1:99999/foo"),
        "http://[REDACTED]@127.0.0.1:99999/foo"
    );

    let secret_cases = [
        ("ftp://alice:s3cr3t@127.0.0.1:21", "alice", "s3cr3t"),
        ("http://alice:s3cr3t@127.0.0.1:99999", "alice", "s3cr3t"),
        ("http://alice:s3cr3t@/path", "alice", "s3cr3t"),
        (
            "http://alice:p@ssw0rd@127.0.0.1:99999/foo",
            "alice",
            "ssw0rd",
        ),
        ("not-a-url alice:s3cr3t@host", "alice", "s3cr3t"),
    ];
    for (raw, user, pass) in secret_cases {
        let redacted = redact_proxy_url(raw);
        assert!(!redacted.contains(user), "redacted leaked user: {redacted}");
        assert!(!redacted.contains(pass), "redacted leaked pass: {redacted}");

        let validate_err = validate_proxy_url(raw);
        match validate_err {
            Err(CoreError::InvalidConfig { detail }) => {
                assert!(!detail.contains(user), "validate leaked user: {detail}");
                assert!(!detail.contains(pass), "validate leaked pass: {detail}");
            }
            other => {
                return Err(CoreError::InvalidConfig {
                    detail: format!("expected InvalidConfig for '{raw}', got {other:?}"),
                });
            }
        }

        let build_err = build_http_client_for_proxy(&ProxyConfig::Custom {
            url: raw.to_owned(),
        });
        match build_err {
            Err(CoreError::InvalidConfig { detail }) => {
                assert!(!detail.contains(user), "build leaked user: {detail}");
                assert!(!detail.contains(pass), "build leaked pass: {detail}");
            }
            other => {
                return Err(CoreError::InvalidConfig {
                    detail: format!("expected InvalidConfig for '{raw}', got {other:?}"),
                });
            }
        }
    }
    Ok(())
}
