//! 下载镜像源抽象与国内镜像（BMCLAPI + 官方源自动回退）路由规则。

mod health;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use url::Url;

use self::health::MirrorHealthTracker;
use crate::error::{CoreError, Result};
pub use crate::platform::config::MirrorPolicy;
use crate::platform::config::{AppConfig, SourceMirrorMode, validate_safe_id};

/// 默认 BMCLAPI 镜像基址。
pub const DEFAULT_BMCLAPI_BASE: &str = "https://bmclapi2.bangbang93.com";

/// 默认 MCIM（Modrinth 社区资源）镜像基址。
pub const DEFAULT_MCIM_BASE: &str = "https://mod.mcimirror.top";

/// 下载资源类别，用于决定精确的域级镜像重写策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKind {
    /// 版本总清单与单版本 JSON（`piston-meta.mojang.com` / `launchermeta.mojang.com`）。
    VersionMetadata,
    /// 游戏客户端本体与资源索引（`piston-data.mojang.com`）。
    ClientData,
    /// 游戏资源对象（`resources.download.minecraft.net`）。
    AssetObject,
    /// Java 依赖库与 natives（`libraries.minecraft.net` 及各 Mod Loader Maven 仓库）。
    Library,
    /// Mod Loader 元数据与安装列表（Fabric Meta / NeoForge Meta 等）。
    LoaderMetadata,
    /// 外置登录组件（`authlib-injector.yushi.moe`）。
    AuthlibInjector,
    /// 社区资源平台 API（如 Modrinth `api.modrinth.com`）。
    CommunityApi,
    /// 社区资源平台 CDN 文件与图片（如 Modrinth `cdn.modrinth.com`）。
    CommunityCdn,
}

/// 镜像源候选地址解析与健康状态反馈接口。
pub trait MirrorProvider: Send + Sync {
    /// 根据资源类别与官方原始 URL，按优先级返回候选下载地址列表。
    fn resolve_candidates(&self, kind: ResourceKind, official_url: &str) -> Result<Vec<String>>;

    /// 上报指定候选地址请求成功与耗时，用于解除冷却并更新延迟感知排序。
    fn report_success(&self, _candidate_url: &str, _latency: Duration) {}

    /// 上报指定候选地址请求失败（`is_rate_limited` 为 `true` 表示命中 HTTP 429 限流）。
    fn report_failure(&self, _candidate_url: &str, _is_rate_limited: bool) {}
}

/// 默认镜像源路由器，支持官方源、BMCLAPI、MCIM 与自定义镜像源自动回退，
/// 并内置按 host 维度的熔断冷却与 EMA 延迟感知排序。
#[derive(Debug, Clone)]
pub struct DefaultMirrorProvider {
    policy: MirrorPolicy,
    version_list_mode: Option<SourceMirrorMode>,
    community_mode: Option<SourceMirrorMode>,
    health: Arc<Mutex<MirrorHealthTracker>>,
}

impl DefaultMirrorProvider {
    /// 使用指定策略构造默认镜像路由器（所有资源类别共享该策略）。
    pub fn new(policy: MirrorPolicy) -> Self {
        Self {
            policy,
            version_list_mode: None,
            community_mode: None,
            health: Arc::new(Mutex::new(MirrorHealthTracker::default())),
        }
    }

    /// 基于全局 [`AppConfig`] 构造分源镜像路由器（文件下载源、版本列表源与社区资源源独立生效）。
    pub fn from_app_config(config: &AppConfig) -> Self {
        Self {
            policy: config.mirror.clone(),
            version_list_mode: Some(config.version_list_mirror),
            community_mode: Some(config.community_mirror),
            health: Arc::new(Mutex::new(MirrorHealthTracker::default())),
        }
    }

    /// 返回当前生效的文件下载镜像策略。
    pub fn policy(&self) -> &MirrorPolicy {
        &self.policy
    }

    /// 在指定时间点解析候选地址并应用健康排序（内部辅助与测试入口）。
    pub(crate) fn resolve_candidates_at(
        &self,
        kind: ResourceKind,
        official_url: &str,
        now: Instant,
    ) -> Result<Vec<String>> {
        let raw = self.resolve_raw_candidates(kind, official_url)?;
        if raw.len() <= 1 {
            return Ok(raw);
        }
        let guard = self
            .health
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(guard.rank_candidates(raw, now))
    }

    /// 在指定时间点上报失败（内部辅助与测试入口）。
    pub(crate) fn report_failure_at(
        &self,
        candidate_url: &str,
        is_rate_limited: bool,
        now: Instant,
    ) {
        let mut guard = self
            .health
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.record_failure(candidate_url, is_rate_limited, now);
    }

    /// 按静态镜像策略生成原始候选地址列表（不含健康排序）。
    fn resolve_raw_candidates(
        &self,
        kind: ResourceKind,
        official_url: &str,
    ) -> Result<Vec<String>> {
        let parsed = Url::parse(official_url).map_err(|err| CoreError::InvalidConfig {
            detail: format!("invalid official url '{official_url}': {err}"),
        })?;

        if matches!(
            kind,
            ResourceKind::VersionMetadata | ResourceKind::LoaderMetadata
        ) && let Some(mode) = self.version_list_mode
        {
            return resolve_with_source_mode(mode, kind, &parsed, official_url);
        }

        if matches!(
            kind,
            ResourceKind::CommunityApi | ResourceKind::CommunityCdn
        ) && let Some(mode) = self.community_mode
        {
            return resolve_with_source_mode(mode, kind, &parsed, official_url);
        }

        match &self.policy {
            MirrorPolicy::OfficialOnly => Ok(vec![official_url.to_owned()]),
            MirrorPolicy::BmclapiOnly => {
                let mirrored = if matches!(
                    kind,
                    ResourceKind::CommunityApi | ResourceKind::CommunityCdn
                ) {
                    rewrite_for_mcim(kind, &parsed, DEFAULT_MCIM_BASE)?
                } else {
                    rewrite_for_bmclapi_compatible(kind, &parsed, DEFAULT_BMCLAPI_BASE)?
                };
                Ok(vec![mirrored.unwrap_or_else(|| official_url.to_owned())])
            }
            MirrorPolicy::Auto => {
                let mut candidates = Vec::with_capacity(2);
                let mirrored = if matches!(
                    kind,
                    ResourceKind::CommunityApi | ResourceKind::CommunityCdn
                ) {
                    rewrite_for_mcim(kind, &parsed, DEFAULT_MCIM_BASE)?
                } else {
                    rewrite_for_bmclapi_compatible(kind, &parsed, DEFAULT_BMCLAPI_BASE)?
                };
                if let Some(mirrored) = mirrored
                    && mirrored != official_url
                {
                    candidates.push(mirrored);
                }
                candidates.push(official_url.to_owned());
                Ok(candidates)
            }
            MirrorPolicy::Custom {
                base_url,
                fallback_official,
            } => {
                let trimmed = validate_custom_mirror_base(base_url)?;
                let mut candidates = Vec::with_capacity(2);
                if let Some(mirrored) = rewrite_for_bmclapi_compatible(kind, &parsed, &trimmed)?
                    && mirrored != official_url
                {
                    candidates.push(mirrored);
                }
                if *fallback_official || candidates.is_empty() {
                    candidates.push(official_url.to_owned());
                }
                Ok(candidates)
            }
        }
    }
}

/// 按独立 [`SourceMirrorMode`] 生成对应资源类别的候选 URL 列表。
fn resolve_with_source_mode(
    mode: SourceMirrorMode,
    kind: ResourceKind,
    parsed: &Url,
    official_url: &str,
) -> Result<Vec<String>> {
    match mode {
        SourceMirrorMode::OfficialOnly => Ok(vec![official_url.to_owned()]),
        SourceMirrorMode::MirrorOnly => {
            let mirrored = if matches!(
                kind,
                ResourceKind::CommunityApi | ResourceKind::CommunityCdn
            ) {
                rewrite_for_mcim(kind, parsed, DEFAULT_MCIM_BASE)?
            } else {
                rewrite_for_bmclapi_compatible(kind, parsed, DEFAULT_BMCLAPI_BASE)?
            };
            Ok(vec![mirrored.unwrap_or_else(|| official_url.to_owned())])
        }
        SourceMirrorMode::Auto => {
            let mut candidates = Vec::with_capacity(2);
            let mirrored = if matches!(
                kind,
                ResourceKind::CommunityApi | ResourceKind::CommunityCdn
            ) {
                rewrite_for_mcim(kind, parsed, DEFAULT_MCIM_BASE)?
            } else {
                rewrite_for_bmclapi_compatible(kind, parsed, DEFAULT_BMCLAPI_BASE)?
            };
            if let Some(mirrored) = mirrored
                && mirrored != official_url
            {
                candidates.push(mirrored);
            }
            candidates.push(official_url.to_owned());
            Ok(candidates)
        }
    }
}

impl MirrorProvider for DefaultMirrorProvider {
    fn resolve_candidates(&self, kind: ResourceKind, official_url: &str) -> Result<Vec<String>> {
        self.resolve_candidates_at(kind, official_url, Instant::now())
    }

    fn report_success(&self, candidate_url: &str, latency: Duration) {
        let mut guard = self
            .health
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.record_success(candidate_url, latency);
    }

    fn report_failure(&self, candidate_url: &str, is_rate_limited: bool) {
        self.report_failure_at(candidate_url, is_rate_limited, Instant::now());
    }
}

/// 按 BMCLAPI 兼容规范将官方 URL 重写为镜像 URL。
fn rewrite_for_bmclapi_compatible(
    kind: ResourceKind,
    official: &Url,
    mirror_base: &str,
) -> Result<Option<String>> {
    let host = official.host_str().unwrap_or_default();
    let path_and_query = match official.query() {
        Some(q) => format!("{}?{q}", official.path()),
        None => official.path().to_owned(),
    };

    let rewritten = match kind {
        ResourceKind::VersionMetadata => {
            if matches!(host, "piston-meta.mojang.com" | "launchermeta.mojang.com") {
                Some(format!("{mirror_base}{path_and_query}"))
            } else {
                None
            }
        }
        ResourceKind::ClientData => {
            if matches!(host, "piston-data.mojang.com" | "launcher.mojang.com") {
                Some(format!("{mirror_base}{path_and_query}"))
            } else {
                None
            }
        }
        ResourceKind::AssetObject => {
            if host == "resources.download.minecraft.net" {
                Some(format!("{mirror_base}/assets{path_and_query}"))
            } else {
                None
            }
        }
        ResourceKind::Library => match host {
            "libraries.minecraft.net" | "maven.fabricmc.net" | "maven.minecraftforge.net" => {
                Some(format!("{mirror_base}/maven{path_and_query}"))
            }
            "files.minecraftforge.net" => strip_path_segment_prefix(&path_and_query, "/maven")
                .map(|rest| format!("{mirror_base}/maven{rest}")),
            "maven.neoforged.net" => strip_path_segment_prefix(&path_and_query, "/releases")
                .map(|rest| format!("{mirror_base}/maven{rest}")),
            "bmclapi2.bangbang93.com" => {
                if path_and_query.starts_with("/optifine/") && mirror_base != DEFAULT_BMCLAPI_BASE {
                    Some(format!("{mirror_base}{path_and_query}"))
                } else {
                    None
                }
            }
            _ => None,
        },
        ResourceKind::LoaderMetadata => match host {
            "meta.fabricmc.net" => Some(format!("{mirror_base}/fabric-meta{path_and_query}")),
            "maven.neoforged.net" => strip_path_segment_prefix(&path_and_query, "/api")
                .map(|rest| format!("{mirror_base}/neoforge/meta/api{rest}")),
            "files.minecraftforge.net" => {
                if official.path() == "/net/minecraftforge/forge/maven-metadata.json" {
                    match official.fragment() {
                        Some(mc) => Some(build_forge_metadata_url(mirror_base, mc)?),
                        None => None,
                    }
                } else {
                    None
                }
            }
            "bmclapi2.bangbang93.com" => {
                if path_and_query.starts_with("/optifine/") && mirror_base != DEFAULT_BMCLAPI_BASE {
                    Some(format!("{mirror_base}{path_and_query}"))
                } else {
                    None
                }
            }
            _ => None,
        },
        ResourceKind::AuthlibInjector => {
            if host == "authlib-injector.yushi.moe" {
                Some(format!(
                    "{mirror_base}/mirrors/authlib-injector{path_and_query}"
                ))
            } else {
                None
            }
        }
        ResourceKind::CommunityApi | ResourceKind::CommunityCdn => None,
    };

    if let Some(ref candidate) = rewritten {
        let _ = Url::parse(candidate).map_err(|err| CoreError::InvalidConfig {
            detail: format!("invalid rewritten mirror url '{candidate}': {err}"),
        })?;
    }

    Ok(rewritten)
}

/// 仅在路径前缀精确匹配、后接 `/` 或后接 `?` 时剥离前缀并返回剩余部分。
fn strip_path_segment_prefix<'a>(path_and_query: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = path_and_query.strip_prefix(prefix)?;
    if rest.is_empty() || rest.starts_with('/') || rest.starts_with('?') {
        Some(rest)
    } else {
        None
    }
}

/// 校验自定义镜像基址合法性并去除尾随 `/`。
fn validate_custom_mirror_base(base_url: &str) -> Result<String> {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(CoreError::InvalidConfig {
            detail: "custom mirror base_url must not be empty".to_owned(),
        });
    }
    if trimmed.contains('?') || trimmed.contains('#') {
        return Err(CoreError::InvalidConfig {
            detail: format!(
                "custom mirror base_url '{trimmed}' must not contain query or fragment"
            ),
        });
    }

    let parsed = Url::parse(trimmed).map_err(|err| CoreError::InvalidConfig {
        detail: format!("invalid custom mirror base_url '{trimmed}': {err}"),
    })?;
    let scheme = parsed.scheme();
    if !matches!(scheme, "http" | "https") {
        return Err(CoreError::InvalidConfig {
            detail: format!("unsupported custom mirror scheme '{scheme}': expected http or https"),
        });
    }

    let authority_prefix = trimmed
        .get(scheme.len()..)
        .and_then(|rest| rest.strip_prefix("://"));
    if !authority_prefix.is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'))
        || !parsed.host_str().is_some_and(|host| !host.is_empty())
    {
        return Err(CoreError::InvalidConfig {
            detail: format!("custom mirror base_url '{trimmed}' is missing host"),
        });
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(CoreError::InvalidConfig {
            detail: format!(
                "custom mirror base_url '{trimmed}' must not contain query or fragment"
            ),
        });
    }

    Ok(trimmed.to_owned())
}

/// 校验 Forge `mc` 版本号并使用 `path_segments_mut` 安全拼接镜像元数据地址。
fn build_forge_metadata_url(mirror_base: &str, mc: &str) -> Result<String> {
    validate_safe_id("forge minecraft version", mc)?;
    if mc
        .chars()
        .any(|ch| matches!(ch, '?' | '#' | '&' | '%') || ch.is_whitespace())
    {
        return Err(CoreError::InvalidConfig {
            detail: format!("unsafe forge minecraft version '{mc}': contains forbidden characters"),
        });
    }

    let mut url = Url::parse(mirror_base).map_err(|err| CoreError::InvalidConfig {
        detail: format!("invalid mirror base url '{mirror_base}': {err}"),
    })?;
    {
        let mut segments = url
            .path_segments_mut()
            .map_err(|()| CoreError::InvalidConfig {
                detail: format!("mirror base url '{mirror_base}' cannot be a base"),
            })?;
        segments.pop_if_empty();
        segments.extend(["forge", "minecraft", mc]);
    }
    Ok(url.into())
}

/// 按 MCIM 镜像规范将 Modrinth API / CDN 官方 URL 重写为镜像 URL。
fn rewrite_for_mcim(kind: ResourceKind, official: &Url, mcim_base: &str) -> Result<Option<String>> {
    let host = official.host_str().unwrap_or_default();
    let path_and_query = match official.query() {
        Some(q) => format!("{}?{q}", official.path()),
        None => official.path().to_owned(),
    };

    let rewritten = match kind {
        ResourceKind::CommunityApi => {
            if host == "api.modrinth.com" {
                Some(format!("{mcim_base}/modrinth{path_and_query}"))
            } else {
                None
            }
        }
        ResourceKind::CommunityCdn => {
            if host == "cdn.modrinth.com" {
                Some(format!("{mcim_base}{path_and_query}"))
            } else {
                None
            }
        }
        _ => None,
    };

    if let Some(ref candidate) = rewritten {
        let _ = Url::parse(candidate).map_err(|err| CoreError::InvalidConfig {
            detail: format!("invalid rewritten mcim url '{candidate}': {err}"),
        })?;
    }

    Ok(rewritten)
}

#[cfg(test)]
#[path = "../../../../tests/net/mirror.rs"]
mod tests;
