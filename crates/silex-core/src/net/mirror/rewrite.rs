//! 域级镜像 URL 重写与自定义镜像基址校验规则。

use url::Url;

use crate::error::{CoreError, Result};
use crate::net::mirror::provider::{DEFAULT_BMCLAPI_BASE, ResourceKind};
use crate::sys::validate_safe_id;

/// 按 BMCLAPI 兼容规范将官方 URL 重写为镜像 URL。
pub(super) fn rewrite_for_bmclapi_compatible(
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
pub(super) fn validate_custom_mirror_base(base_url: &str) -> Result<String> {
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
pub(super) fn rewrite_for_mcim(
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
