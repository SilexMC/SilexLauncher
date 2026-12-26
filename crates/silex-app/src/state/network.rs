//! 应用共享网络客户端与社区图片缓存服务构造器。

use std::sync::Arc;

use silex_content::cache::{ImageCache, RemoteCache, UrlCandidateResolver};
use silex_core::config::{AppConfig, MirrorPolicy};
use silex_core::net::{
    DefaultMirrorProvider, HttpClientOptions, MirrorProvider, ResourceKind, build_http_client,
};

/// 基于当前应用配置构建共享 HTTP 客户端（代理配置非法时安全回退至默认客户端）。
pub(super) fn build_shared_http_client(config: &AppConfig) -> reqwest::Client {
    match build_http_client(&HttpClientOptions::from_app_config(config)) {
        Ok(client) => client,
        Err(err) => {
            tracing::warn!(
                %err,
                "failed to build configured HTTP client, falling back to default"
            );
            build_http_client(&HttpClientOptions::default())
                .unwrap_or_else(|_| reqwest::Client::new())
        }
    }
}

/// 构造社区 CDN 图片候选地址解析器（基于 `DefaultMirrorProvider` 与 `ResourceKind::CommunityCdn`）。
///
/// 对于 Modrinth 返回的 `*_96.webp` 静态缩略图，优先尝试同路径无后缀的原图 `.webp`
/// （以保留 Prominence II 等整合包的原始动图 WebP），失败时自动回退至 `_96.webp`。
fn build_image_url_resolver(policy: MirrorPolicy) -> UrlCandidateResolver {
    let provider = DefaultMirrorProvider::new(policy);
    Arc::new(move |url: &str| {
        let mut candidates = Vec::new();
        if let Some(stem) = url
            .strip_suffix("_96.webp")
            .filter(|s| s.contains("cdn.modrinth.com/data/"))
        {
            let original = format!("{stem}.webp");
            if let Ok(orig_list) =
                provider.resolve_candidates(ResourceKind::CommunityCdn, &original)
            {
                candidates.extend(orig_list);
            } else {
                candidates.push(original);
            }
        }
        if let Ok(fallback_list) = provider.resolve_candidates(ResourceKind::CommunityCdn, url) {
            for item in fallback_list {
                if !candidates.contains(&item) {
                    candidates.push(item);
                }
            }
        } else if !candidates.contains(&url.to_owned()) {
            candidates.push(url.to_owned());
        }
        candidates
    })
}

/// 构造共享图标缓存管理器。
pub(super) fn build_image_cache(
    remote_cache: Option<&Arc<RemoteCache>>,
    http_client: &reqwest::Client,
    policy: MirrorPolicy,
) -> Option<Arc<ImageCache>> {
    remote_cache.map(|cache| {
        Arc::new(ImageCache::new(
            Arc::clone(cache),
            http_client.clone(),
            build_image_url_resolver(policy),
        ))
    })
}
