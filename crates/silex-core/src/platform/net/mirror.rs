//! 下载镜像源抽象与国内镜像（BMCLAPI + 官方源自动回退）路由规则。

use url::Url;

use crate::error::{CoreError, Result};
pub use crate::platform::config::MirrorPolicy;
use crate::platform::config::validate_safe_id;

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
fn rewrite_for_mcim(
    kind: ResourceKind,
    official: &Url,
    mcim_base: &str,
) -> Result<Option<String>> {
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
mod tests {
    use super::*;

    #[test]
    fn community_api_auto_rewrites_to_mcim_with_official_fallback() -> Result<()> {
        let provider = DefaultMirrorProvider::new(MirrorPolicy::Auto);
        let official = "https://api.modrinth.com/v2/search?query=sodium&limit=20";
        let candidates = provider.resolve_candidates(ResourceKind::CommunityApi, official)?;
        assert_eq!(
            candidates,
            vec![
                format!("{DEFAULT_MCIM_BASE}/modrinth/v2/search?query=sodium&limit=20"),
                official.to_owned(),
            ]
        );
        Ok(())
    }

    #[test]
    fn community_cdn_auto_rewrites_to_mcim_with_official_fallback() -> Result<()> {
        let provider = DefaultMirrorProvider::new(MirrorPolicy::Auto);
        let official = "https://cdn.modrinth.com/data/AANobbMI/icon.png";
        let candidates = provider.resolve_candidates(ResourceKind::CommunityCdn, official)?;
        assert_eq!(
            candidates,
            vec![
                format!("{DEFAULT_MCIM_BASE}/data/AANobbMI/icon.png"),
                official.to_owned(),
            ]
        );
        Ok(())
    }

    #[test]
    fn community_official_only_keeps_official_url() -> Result<()> {
        let provider = DefaultMirrorProvider::new(MirrorPolicy::OfficialOnly);
        let api_url = "https://api.modrinth.com/v2/project/sodium";
        let cdn_url = "https://cdn.modrinth.com/data/AANobbMI/versions/1/sodium.jar";

        assert_eq!(
            provider.resolve_candidates(ResourceKind::CommunityApi, api_url)?,
            vec![api_url.to_owned()]
        );
        assert_eq!(
            provider.resolve_candidates(ResourceKind::CommunityCdn, cdn_url)?,
            vec![cdn_url.to_owned()]
        );
        Ok(())
    }

    #[test]
    fn community_bmclapi_only_prefers_mcim_without_official_fallback() -> Result<()> {
        let provider = DefaultMirrorProvider::new(MirrorPolicy::BmclapiOnly);
        let api_url = "https://api.modrinth.com/v2/project/sodium";
        let cdn_url = "https://cdn.modrinth.com/data/AANobbMI/icon.png";

        assert_eq!(
            provider.resolve_candidates(ResourceKind::CommunityApi, api_url)?,
            vec![format!("{DEFAULT_MCIM_BASE}/modrinth/v2/project/sodium")]
        );
        assert_eq!(
            provider.resolve_candidates(ResourceKind::CommunityCdn, cdn_url)?,
            vec![format!("{DEFAULT_MCIM_BASE}/data/AANobbMI/icon.png")]
        );
        Ok(())
    }

    #[test]
    fn community_custom_policy_falls_back_to_official() -> Result<()> {
        let provider = DefaultMirrorProvider::new(MirrorPolicy::Custom {
            base_url: "https://mirror.example.com".to_owned(),
            fallback_official: false,
        });
        let api_url = "https://api.modrinth.com/v2/search?q=iris";
        let cdn_url = "https://cdn.modrinth.com/data/abc/icon.png";

        assert_eq!(
            provider.resolve_candidates(ResourceKind::CommunityApi, api_url)?,
            vec![api_url.to_owned()]
        );
        assert_eq!(
            provider.resolve_candidates(ResourceKind::CommunityCdn, cdn_url)?,
            vec![cdn_url.to_owned()]
        );
        Ok(())
    }

    #[test]
    fn community_non_modrinth_hosts_are_not_rewritten() -> Result<()> {
        let auto = DefaultMirrorProvider::new(MirrorPolicy::Auto);
        let bmcl = DefaultMirrorProvider::new(MirrorPolicy::BmclapiOnly);
        let other_api = "https://api.curseforge.com/v1/mods/search";
        let other_cdn = "https://edge.forgecdn.net/files/1234/mod.jar";

        assert_eq!(
            auto.resolve_candidates(ResourceKind::CommunityApi, other_api)?,
            vec![other_api.to_owned()]
        );
        assert_eq!(
            bmcl.resolve_candidates(ResourceKind::CommunityApi, other_api)?,
            vec![other_api.to_owned()]
        );
        assert_eq!(
            auto.resolve_candidates(ResourceKind::CommunityCdn, other_cdn)?,
            vec![other_cdn.to_owned()]
        );
        assert_eq!(
            bmcl.resolve_candidates(ResourceKind::CommunityCdn, other_cdn)?,
            vec![other_cdn.to_owned()]
        );
        Ok(())
    }
}
