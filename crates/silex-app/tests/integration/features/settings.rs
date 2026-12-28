//! 设置切片纯逻辑测试（并发数钳制与自定义镜像地址校验）。

use silex_app::test_support::features::settings::{
    MAX_CONCURRENCY, MIN_CONCURRENCY, clamp_concurrency, validate_mirror_base_url,
};

#[test]
fn settings_validators_clamp_concurrency_and_validate_mirror_urls() {
    assert_eq!(clamp_concurrency(0), MIN_CONCURRENCY);
    assert_eq!(clamp_concurrency(32), 32);
    assert_eq!(clamp_concurrency(999), MAX_CONCURRENCY);

    assert_eq!(
        validate_mirror_base_url("  https://bmclapi2.bangbang93.com/  ")
            .ok()
            .as_deref(),
        Some("https://bmclapi2.bangbang93.com")
    );
    assert!(validate_mirror_base_url("ftp://example.com").is_err());
    assert!(validate_mirror_base_url("https://").is_err());
    assert!(validate_mirror_base_url("https://bad host.com").is_err());
}
