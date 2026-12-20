//! 共享 HTTP 客户端构建器，统一配置 User-Agent、超时与代理策略。
//!
//! 构建出的 [`reqwest::Client`] 可直接注入 `mc-authkit` 认证流程以及后续下载器，
//! 确保全应用网络请求在代理与超时行为上保持一致。

use std::time::Duration;

use url::Url;

use crate::config::{AppConfig, ProxyConfig};
use crate::error::{CoreError, Result};

/// 默认 TCP/TLS 连接超时时长。
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// 默认单次读取空闲超时时长。
pub const DEFAULT_READ_TIMEOUT: Duration = Duration::from_secs(30);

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
    pub fn from_proxy(proxy: ProxyConfig) -> Self {
        Self {
            proxy,
            ..Self::default()
        }
    }

    /// 从应用全局配置提取网络代理设置并构造客户端选项。
    pub fn from_app_config(config: &AppConfig) -> Self {
        Self::from_proxy(config.proxy.clone())
    }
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

    let parsed = Url::parse(trimmed).map_err(|err| CoreError::InvalidConfig {
        detail: format!("invalid proxy url '{trimmed}': {err}"),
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
            detail: format!("proxy url '{trimmed}' is missing host"),
        });
    }

    let has_host = parsed.host_str().is_some_and(|host| !host.is_empty());
    if !has_host {
        return Err(CoreError::InvalidConfig {
            detail: format!("proxy url '{trimmed}' is missing host"),
        });
    }

    Ok(parsed)
}

/// 按给定选项构建共享 [`reqwest::Client`]。
pub fn build_http_client(options: &HttpClientOptions) -> Result<reqwest::Client> {
    let user_agent = options.user_agent.trim();
    if user_agent.is_empty() {
        return Err(CoreError::InvalidConfig {
            detail: "user_agent must not be empty".to_owned(),
        });
    }

    if options.connect_timeout.is_zero() {
        return Err(CoreError::InvalidConfig {
            detail: "connect_timeout must be greater than zero".to_owned(),
        });
    }

    if options.read_timeout.is_zero() {
        return Err(CoreError::InvalidConfig {
            detail: "read_timeout must be greater than zero".to_owned(),
        });
    }

    if let Some(timeout) = options.request_timeout
        && timeout.is_zero()
    {
        return Err(CoreError::InvalidConfig {
            detail: "request_timeout must be greater than zero".to_owned(),
        });
    }

    let mut builder = reqwest::Client::builder()
        .user_agent(user_agent)
        .connect_timeout(options.connect_timeout)
        .read_timeout(options.read_timeout);

    if let Some(timeout) = options.request_timeout {
        builder = builder.timeout(timeout);
    }

    builder = match &options.proxy {
        ProxyConfig::System => builder,
        ProxyConfig::Direct => builder.no_proxy(),
        ProxyConfig::Custom { url } => {
            let validated = validate_proxy_url(url)?;
            let proxy = reqwest::Proxy::all(validated.as_str()).map_err(|err| {
                CoreError::InvalidConfig {
                    detail: format!("failed to configure proxy '{url}': {err}"),
                }
            })?;
            builder.proxy(proxy)
        }
    };

    builder.build().map_err(|err| CoreError::InvalidConfig {
        detail: format!("failed to build http client: {err}"),
    })
}

/// 基于指定代理配置使用默认超时与默认 User-Agent 构建 [`reqwest::Client`]。
pub fn build_http_client_for_proxy(proxy: &ProxyConfig) -> Result<reqwest::Client> {
    let options = HttpClientOptions::from_proxy(proxy.clone());
    build_http_client(&options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::LauncherPaths;

    #[test]
    fn default_user_agent_matches_package_version() {
        let ua = default_user_agent();
        assert_eq!(ua, format!("SilexLauncher/{}", env!("CARGO_PKG_VERSION")));
        assert!(ua.starts_with("SilexLauncher/"));
    }

    #[test]
    fn system_and_direct_proxies_build_client_successfully() -> Result<()> {
        let _system = build_http_client_for_proxy(&ProxyConfig::System)?;
        let _direct = build_http_client_for_proxy(&ProxyConfig::Direct)?;

        let paths = LauncherPaths::from_root("sandbox");
        let cfg = AppConfig::with_default_minecraft_dir(paths.default_minecraft_dir());
        let opts = HttpClientOptions::from_app_config(&cfg);
        assert_eq!(opts.proxy, ProxyConfig::System);
        assert_eq!(opts.request_timeout, None);
        let _from_cfg = build_http_client(&opts)?;
        Ok(())
    }

    #[test]
    fn custom_proxy_supports_http_https_socks5_and_socks5h() -> Result<()> {
        let valid_urls = [
            "http://127.0.0.1:7890",
            "https://proxy.example.com:8443",
            "socks5://127.0.0.1:1080",
            "socks5h://127.0.0.1:1080",
        ];

        for raw in valid_urls {
            let parsed = validate_proxy_url(raw)?;
            assert!(parsed.host_str().is_some());
            let _client = build_http_client_for_proxy(&ProxyConfig::Custom {
                url: raw.to_owned(),
            })?;
        }
        Ok(())
    }

    #[test]
    fn invalid_proxy_urls_return_invalid_config_error() {
        let invalid_urls = [
            "",
            "   ",
            "not a valid url",
            "ftp://127.0.0.1:21",
            "http:///path",
            "socks5:///path",
        ];

        for raw in invalid_urls {
            let err = validate_proxy_url(raw);
            assert!(
                matches!(err, Err(CoreError::InvalidConfig { .. })),
                "expected InvalidConfig for '{raw}', got: {err:?}"
            );

            let build_err = build_http_client_for_proxy(&ProxyConfig::Custom {
                url: raw.to_owned(),
            });
            assert!(
                matches!(build_err, Err(CoreError::InvalidConfig { .. })),
                "expected InvalidConfig when building client for '{raw}', got: {build_err:?}"
            );
        }
    }

    #[test]
    fn empty_user_agent_or_zero_timeouts_are_rejected() {
        let cases = [
            HttpClientOptions {
                user_agent: "   ".to_owned(),
                ..HttpClientOptions::default()
            },
            HttpClientOptions {
                connect_timeout: Duration::ZERO,
                ..HttpClientOptions::default()
            },
            HttpClientOptions {
                read_timeout: Duration::ZERO,
                ..HttpClientOptions::default()
            },
            HttpClientOptions {
                request_timeout: Some(Duration::ZERO),
                ..HttpClientOptions::default()
            },
        ];

        for opts in &cases {
            assert!(matches!(
                build_http_client(opts),
                Err(CoreError::InvalidConfig { .. })
            ));
        }
    }
}
