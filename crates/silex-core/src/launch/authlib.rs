//! `authlib-injector` 自动获取、SHA-256 校验、离线缓存回退与 JVM 注入参数构造门面。

mod cache;
mod injector;

pub use injector::{
    AUTHLIB_INJECTOR_JAR_FILENAME, AUTHLIB_INJECTOR_LATEST_URL, AUTHLIB_INJECTOR_META_FILENAME,
    AuthlibInjectorArtifact, AuthlibInjectorChecksums, AuthlibInjectorRequest, AuthlibInjectorSpec,
    PreparedAuthlibInjector, ensure_authlib_injector_jar, ensure_authlib_injector_jar_from_url,
    fetch_latest_artifact, fetch_latest_artifact_from_url,
    fetch_latest_artifact_from_url_with_cancel, fetch_latest_artifact_with_cancel,
};
