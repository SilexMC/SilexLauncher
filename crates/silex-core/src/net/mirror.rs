//! 下载镜像源抽象与国内镜像（BMCLAPI + 官方源自动回退）路由规则。

use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::{CoreError, Result};

/// 默认 BMCLAPI 镜像基址。
pub const DEFAULT_BMCLAPI_BASE: &str = "https://bmclapi2.bangbang93.com";

/// 下载资源类别，用于决定精确的域级镜像重写策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKind {
    /// 版本总清单与单版本 JSON（`piston-meta.mojang.com` / `launchermeta.mojang.com`）。
    VersionMetadata,
    /// 游戏客户端本体与资源索引（`piston-data.mojang.com`）。
    ClientData,
    /// 游戏资源对象（`resources.download.minecraft.net`）。
    AssetObject,
    /// Java 依赖库与 natives（`libraries.minecraft.net`）。
    Library,
    /// 外置登录组件（`authlib-injector.yushi.moe`）。
    AuthlibInjector,
}

/// 下载镜像源策略。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "policy", rename_all = "snake_case")]
pub enum MirrorPolicy {
    /// 自动模式（默认）：优先 BMCLAPI，单文件失败自动回退至 Mojang 官方源。
    #[default]
    Auto,
    /// 仅直连 Mojang 官方源。
    OfficialOnly,
    /// 仅使用 BMCLAPI。
    BmclapiOnly,
    /// 自定义镜像基址。
    Custom {
        /// 自定义镜像根地址（例如 `https://mirror.example.com`）。
        base_url: String,
        /// 镜像请求失败时是否回退官方源。
        fallback_official: bool,
    },
}

/// 镜像源候选地址解析接口。
pub trait MirrorProvider: Send + Sync {
    /// 根据资源类别与官方原始 URL，按优先级返回候选下载地址列表。
    fn resolve_candidates(&self, kind: ResourceKind, official_url: &str) -> Result<Vec<String>>;
}

/// 默认镜像源路由器，支持官方源、BMCLAPI 与自定义镜像源自动回退。
#[derive(Debug, Clone)]
pub struct DefaultMirrorProvider {
    policy: MirrorPolicy,
}

impl DefaultMirrorProvider {
    /// 使用指定策略构造默认镜像路由器。
    pub fn new(policy: MirrorPolicy) -> Self {
        Self { policy }
    }

    /// 返回当前生效的镜像策略。
    pub fn policy(&self) -> &MirrorPolicy {
        &self.policy
    }
}

impl MirrorProvider for DefaultMirrorProvider {
    fn resolve_candidates(&self, kind: ResourceKind, official_url: &str) -> Result<Vec<String>> {
        let parsed = Url::parse(official_url).map_err(|err| CoreError::InvalidConfig {
            detail: format!("invalid official url '{official_url}': {err}"),
        })?;

        match &self.policy {
            MirrorPolicy::OfficialOnly => Ok(vec![official_url.to_owned()]),
            MirrorPolicy::BmclapiOnly => {
                let mirrored = rewrite_for_bmclapi_compatible(kind, &parsed, DEFAULT_BMCLAPI_BASE)?;
                Ok(vec![mirrored.unwrap_or_else(|| official_url.to_owned())])
            }
            MirrorPolicy::Auto => {
                let mut candidates = Vec::with_capacity(2);
                if let Some(mirrored) =
                    rewrite_for_bmclapi_compatible(kind, &parsed, DEFAULT_BMCLAPI_BASE)?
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
                let trimmed = base_url.trim_end_matches('/');
                if trimmed.is_empty() {
                    return Err(CoreError::InvalidConfig {
                        detail: "custom mirror base_url must not be empty".to_owned(),
                    });
                }
                let mut candidates = Vec::with_capacity(2);
                if let Some(mirrored) = rewrite_for_bmclapi_compatible(kind, &parsed, trimmed)?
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
        ResourceKind::Library => {
            if host == "libraries.minecraft.net" {
                Some(format!("{mirror_base}/maven{path_and_query}"))
            } else {
                None
            }
        }
        ResourceKind::AuthlibInjector => {
            if host == "authlib-injector.yushi.moe" {
                Some(format!(
                    "{mirror_base}/mirrors/authlib-injector{path_and_query}"
                ))
            } else {
                None
            }
        }
    };

    if let Some(ref candidate) = rewritten {
        let _ = Url::parse(candidate).map_err(|err| CoreError::InvalidConfig {
            detail: format!("invalid rewritten mirror url '{candidate}': {err}"),
        })?;
    }

    Ok(rewritten)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_policy_prefers_bmclapi_with_official_fallback() -> Result<()> {
        let provider = DefaultMirrorProvider::new(MirrorPolicy::Auto);

        let manifest = provider.resolve_candidates(
            ResourceKind::VersionMetadata,
            "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json",
        )?;
        assert_eq!(
            manifest,
            vec![
                "https://bmclapi2.bangbang93.com/mc/game/version_manifest_v2.json",
                "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json",
            ]
        );

        let asset = provider.resolve_candidates(
            ResourceKind::AssetObject,
            "https://resources.download.minecraft.net/ab/abcdef1234",
        )?;
        assert_eq!(
            asset,
            vec![
                "https://bmclapi2.bangbang93.com/assets/ab/abcdef1234",
                "https://resources.download.minecraft.net/ab/abcdef1234",
            ]
        );

        let lib = provider.resolve_candidates(
            ResourceKind::Library,
            "https://libraries.minecraft.net/com/mojang/brigadier/1.0.18/brigadier-1.0.18.jar",
        )?;
        assert_eq!(
            lib,
            vec![
                "https://bmclapi2.bangbang93.com/maven/com/mojang/brigadier/1.0.18/brigadier-1.0.18.jar",
                "https://libraries.minecraft.net/com/mojang/brigadier/1.0.18/brigadier-1.0.18.jar",
            ]
        );

        let ali = provider.resolve_candidates(
            ResourceKind::AuthlibInjector,
            "https://authlib-injector.yushi.moe/artifact/latest.json",
        )?;
        assert_eq!(
            ali,
            vec![
                "https://bmclapi2.bangbang93.com/mirrors/authlib-injector/artifact/latest.json",
                "https://authlib-injector.yushi.moe/artifact/latest.json",
            ]
        );
        Ok(())
    }

    #[test]
    fn official_only_policy_keeps_single_url() -> Result<()> {
        let provider = DefaultMirrorProvider::new(MirrorPolicy::OfficialOnly);
        let urls = provider.resolve_candidates(
            ResourceKind::ClientData,
            "https://piston-data.mojang.com/v1/objects/abc/client.jar",
        )?;
        assert_eq!(
            urls,
            vec!["https://piston-data.mojang.com/v1/objects/abc/client.jar"]
        );
        Ok(())
    }
}
