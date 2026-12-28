//! 桌面应用公开配置测试。

use silex_app::test_support::infra::{DEFAULT_MICROSOFT_CLIENT_ID, resolve_microsoft_client_id};

#[test]
fn default_client_id_is_non_empty() {
    assert!(!DEFAULT_MICROSOFT_CLIENT_ID.is_empty());
    assert!(!resolve_microsoft_client_id().is_empty());
}
