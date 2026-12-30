//! 共享 HTTP 客户端构建器，统一配置 User-Agent、超时与代理策略。
//!
//! 构建出的 [`reqwest::Client`] 可直接注入 `mc-authkit` 认证流程以及后续下载器，
//! 确保全应用网络请求在代理与超时行为上保持一致。

use std::time::Duration;

use url::Url;

use crate::error::{CoreError, Result};
use crate::net::policy::ProxyConfig;

/// 默认 TCP/TLS 连接超时时长。
const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// 默认单次读取空闲超时时长。
const DEFAULT_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// 共享客户端连接池空闲超时时长。
const DEFAULT_POOL_IDLE_TIMEOUT: Duration = Duration::from_secs(90);

/// 共享客户端单主机最大空闲连接数。
const DEFAULT_POOL_MAX_IDLE_PER_HOST: usize = 16;

/// 共享客户端 TCP keepalive 探测间隔。
const DEFAULT_TCP_KEEPALIVE: Duration = Duration::from_secs(60);

/// 返回启动器默认的 `User-Agent` 字符串（格式为 `SilexLauncher/<version>`）。
pub fn default_user_agent() -> String {
    format!("SilexLauncher/{}", env!("CARGO_PKG_VERSION"))
}

/// 共享 `reqwest::Client` 构建选项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpClientOptions {
    /// 请求头中使用的 `User-Agent`。
    pub user_agent: String,
    /// 建立连接阶段超时时长。
    pub connect_timeout: Duration,
    /// 流式读取相邻数据包之间的空闲超时时长。
    pub read_timeout: Duration,
    /// 可选的整次请求总超时时长；默认为 `None`，避免截断大文件流式下载。
    pub request_timeout: Option<Duration>,
    /// 网络代理策略。
    pub proxy: ProxyConfig,
}

impl Default for HttpClientOptions {
    fn default() -> Self {
        Self {
            user_agent: default_user_agent(),
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            read_timeout: DEFAULT_READ_TIMEOUT,
            request_timeout: None,
            proxy: ProxyConfig::System,
        }
    }
}

impl HttpClientOptions {
    /// 使用指定代理策略构造默认 HTTP 客户端选项。
    pub(crate) fn from_proxy(proxy: ProxyConfig) -> Self {
        Self {
            proxy,
            ..Self::default()
        }
    }
}

/// 将代理 URL 中的用户名与密码脱敏为 `[REDACTED]`，避免错误日志泄露凭据。
fn redact_proxy_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(parsed) = Url::parse(trimmed) {
        if parsed.username().is_empty() && parsed.password().is_none() {
            return trimmed.to_owned();
        }
        if let Some(redacted) = redact_authority_userinfo(trimmed) {
            return redacted;
        }
        let host = parsed.host_str().unwrap_or("");
        let port = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
        let query = parsed.query().map(|q| format!("?{q}")).unwrap_or_default();
        let fragment = parsed
            .fragment()
            .map(|f| format!("#{f}"))
            .unwrap_or_default();
        return format!(
            "{}://[REDACTED]@{host}{port}{}{query}{fragment}",
            parsed.scheme(),
            parsed.path()
        );
    }

    if let Some(redacted) = redact_authority_userinfo(trimmed) {
        return redacted;
    }
    if let Some((_before, after)) = trimmed.rsplit_once('@') {
        return format!("[REDACTED]@{after}");
    }
    trimmed.to_owned()
}

/// 在 `://` 后的 authority 段定位最后一个 `@`，将其之前的凭据替换为 `[REDACTED]`。
fn redact_authority_userinfo(raw: &str) -> Option<String> {
    let scheme_end = raw.find("://")?;
    let authority_start = scheme_end + 3;
    let after_scheme = raw.get(authority_start..)?;
    let authority_len = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let authority = after_scheme.get(..authority_len)?;
    let at_pos = authority.rfind('@')?;
    let rest = after_scheme.get(at_pos + 1..)?;
    let prefix = raw.get(..authority_start)?;
    Some(format!("{prefix}[REDACTED]@{rest}"))
}

/// 校验自定义代理 URL 的合法性。
///
/// 仅允许 `http`、`https`、`socks5`、`socks5h` 四种协议，且必须包含非空主机名。
pub fn validate_proxy_url(raw: &str) -> Result<Url> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidConfig {
            detail: "proxy url must not be empty".to_owned(),
        });
    }
    let redacted = redact_proxy_url(trimmed);

    let parsed = Url::parse(trimmed).map_err(|err| CoreError::InvalidConfig {
        detail: format!("invalid proxy url '{redacted}': {err}"),
    })?;

    let scheme = parsed.scheme();
    if !matches!(scheme, "http" | "https" | "socks5" | "socks5h") {
        return Err(CoreError::InvalidConfig {
            detail: format!(
                "unsupported proxy scheme '{scheme}': expected http, https, socks5 or socks5h"
            ),
        });
    }

    // 显式拒绝缺失 `://` 或紧跟第三条斜杠（如 `http:///path`）的空主机写法，
    // 避免 WHATWG URL 解析器将后续路径段吞并为主机名。
    let authority_prefix = trimmed
        .get(scheme.len()..)
        .and_then(|rest| rest.strip_prefix("://"));
    if !authority_prefix.is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/')) {
        return Err(CoreError::InvalidConfig {
            detail: format!("proxy url '{redacted}' is missing host"),
        });
    }

    let has_host = parsed.host_str().is_some_and(|host| !host.is_empty());
    if !has_host {
        return Err(CoreError::InvalidConfig {
            detail: format!("proxy url '{redacted}' is missing host"),
        });
    }

    Ok(parsed)
}

/// 按给定选项构建共享 [`reqwest::Client`]。
pub fn build_http_client(options: &HttpClientOptions) -> Result<reqwest::Client> {
    build_http_client_inner(
        &options.user_agent,
        options.connect_timeout,
        options.read_timeout,
        options.request_timeout,
        &options.proxy,
    )
}

/// 基于指定代理配置使用默认超时与默认 User-Agent 构建 [`reqwest::Client`]。
pub fn build_http_client_for_proxy(proxy: &ProxyConfig) -> Result<reqwest::Client> {
    let user_agent = default_user_agent();
    build_http_client_inner(
        &user_agent,
        DEFAULT_CONNECT_TIMEOUT,
        DEFAULT_READ_TIMEOUT,
        None,
        proxy,
    )
}

fn build_http_client_inner(
    user_agent: &str,
    connect_timeout: Duration,
    read_timeout: Duration,
    request_timeout: Option<Duration>,
    proxy: &ProxyConfig,
) -> Result<reqwest::Client> {
    let user_agent = user_agent.trim();
    if user_agent.is_empty() {
        return Err(CoreError::InvalidConfig {
            detail: "user_agent must not be empty".to_owned(),
        });
    }

    if connect_timeout.is_zero() {
        return Err(CoreError::InvalidConfig {
            detail: "connect_timeout must be greater than zero".to_owned(),
        });
    }

    if read_timeout.is_zero() {
        return Err(CoreError::InvalidConfig {
            detail: "read_timeout must be greater than zero".to_owned(),
        });
    }

    if let Some(timeout) = request_timeout
        && timeout.is_zero()
    {
        return Err(CoreError::InvalidConfig {
            detail: "request_timeout must be greater than zero".to_owned(),
        });
    }

    let mut builder = reqwest::Client::builder()
        .user_agent(user_agent)
        .connect_timeout(connect_timeout)
        .read_timeout(read_timeout)
        .pool_idle_timeout(DEFAULT_POOL_IDLE_TIMEOUT)
        .pool_max_idle_per_host(DEFAULT_POOL_MAX_IDLE_PER_HOST)
        .tcp_keepalive(DEFAULT_TCP_KEEPALIVE);

    if let Some(timeout) = request_timeout {
        builder = builder.timeout(timeout);
    }

    builder = match proxy {
        ProxyConfig::System => builder,
        ProxyConfig::Direct => builder.no_proxy(),
        ProxyConfig::Custom { url } => {
            let validated = validate_proxy_url(url)?;
            let redacted = redact_proxy_url(url);
            let proxy = reqwest::Proxy::all(validated.as_str()).map_err(|err| {
                CoreError::InvalidConfig {
                    detail: format!(
                        "failed to configure proxy '{redacted}': {}",
                        err.without_url()
                    ),
                }
            })?;
            builder.proxy(proxy)
        }
    };

    builder.build().map_err(|err| CoreError::InvalidConfig {
        detail: format!("failed to build http client: {err}"),
    })
}

#[cfg(test)]
#[path = "../../tests/unit/net/client.rs"]
mod tests;
