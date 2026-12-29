//! `silex-content::error` 基础错误转换测试。

use silex_content::ContentError;
use silex_core::CoreError;

#[test]
fn core_error_converts_into_content_error() {
    let core_err = CoreError::InvalidConfig {
        detail: "sample".to_owned(),
    };
    let content_err: ContentError = core_err.into();
    assert!(matches!(content_err, ContentError::Core(_)));
}
