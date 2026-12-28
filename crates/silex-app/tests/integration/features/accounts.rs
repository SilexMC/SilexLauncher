//! 账号切片纯逻辑测试（UUID 缩略格式与认证错误本地化）。

use silex_app::test_support::features::accounts::{format_short_uuid, localize_auth_error};
use silex_core::CoreError;
use silex_core::auth::mc_authkit::{AuthError, XstsErrorCode};

#[test]
fn short_uuid_formatter_preserves_short_and_compacts_standard_uuids() {
    assert_eq!(
        format_short_uuid("8f3a1234-5678-90ab-cdef-12345678aa22"),
        "8f3a...aa22"
    );
    assert_eq!(format_short_uuid("short-id"), "short-id");
}

#[test]
fn localize_auth_error_maps_xsts_and_keyring_variants() {
    rust_i18n::set_locale("zh-CN");
    let no_xbox = localize_auth_error(&CoreError::Auth(AuthError::Xsts(
        XstsErrorCode::NoXboxAccount,
    )));
    assert!(no_xbox.contains("Xbox"));

    let underage = localize_auth_error(&CoreError::Auth(AuthError::Xsts(
        XstsErrorCode::ChildAccountNeedsFamilyConsent,
    )));
    assert!(!underage.is_empty());

    let keyring = localize_auth_error(&CoreError::KeyringUnavailable {
        detail: "denied".to_owned(),
    });
    assert!(keyring.contains("凭据库"));
}
