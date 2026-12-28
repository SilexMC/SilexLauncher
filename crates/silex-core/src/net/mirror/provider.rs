//! 镜像源候选地址解析接口与默认路由器实现。

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use url::Url;

use super::health::MirrorHealthTracker;
use super::rewrite::{
    rewrite_for_bmclapi_compatible, rewrite_for_mcim, validate_custom_mirror_base,
};
use crate::error::{CoreError, Result};
use crate::net::policy::{MirrorPolicy, SourceMirrorMode};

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

    /// 构造分源镜像路由器（文件下载源、版本列表源与社区资源源独立生效）。
    pub fn with_source_modes(
        policy: MirrorPolicy,
        version_list_mode: SourceMirrorMode,
        community_mode: SourceMirrorMode,
    ) -> Self {
        Self {
            policy,
            version_list_mode: Some(version_list_mode),
            community_mode: Some(community_mode),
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

#[cfg(test)]
#[path = "../../../tests/unit/net/mirror/provider.rs"]
mod tests;
