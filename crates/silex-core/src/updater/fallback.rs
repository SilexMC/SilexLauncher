//! GitHub Releases 网页端降级查询请求编排模块。
//!
//! 当未认证的 `api.github.com` 触发 HTTP 403 / 429 频率限制（常见于代理、校园网或共享出口 IP）时，
//! 自动回退至 `github.com` 网页公开端点（`releases/latest`、`releases.atom` 与 `releases/expanded_assets`），
//! 绕过每 IP 每小时 60 次的 REST API 配额限制，同时保留版本号比对、更新日志摘要与 SHA-256 校验能力。

use serde::Deserialize;

use crate::error::{CoreError, Result};
use crate::updater::github::{
    ReleaseAsset, ReleaseInfo, UpdateCheckOptions, UpdateCheckResult, select_platform_asset,
};
use crate::updater::html_parse::{AtomReleaseEntry, parse_expanded_assets, parse_releases_atom};
use crate::updater::version::SemVer;

#[derive(Debug, Deserialize)]
struct LatestReleaseWebDto {
    tag_name: String,
}

/// 通过 `github.com` 网页端公开端点检查更新，作为 `api.github.com` 限流时的降级通道。
pub(super) async fn check_github_release_via_web(
    client: &reqwest::Client,
    options: &UpdateCheckOptions,
    current: &SemVer,
) -> Result<UpdateCheckResult> {
    let web_base = options.web_base.trim_end_matches('/');

    let selected = if options.include_prerelease {
        resolve_latest_via_atom(client, web_base, options).await?
    } else {
        resolve_latest_stable_via_web(client, web_base, options).await?
    };

    let Some((latest_ver, entry)) = selected else {
        return Ok(UpdateCheckResult::NoReleases);
    };

    if latest_ver <= *current {
        return Ok(UpdateCheckResult::UpToDate {
            latest_tag: entry.tag_name,
        });
    }

    // 发现新版本后再拉取平台资产与摘要；即使资产列表拉取失败也降级为无自动资产（引导跳转发布页）。
    let assets = fetch_expanded_assets(client, web_base, options, &entry.tag_name)
        .await
        .unwrap_or_else(|err| {
            tracing::warn!(
                tag = %entry.tag_name,
                %err,
                "failed to fetch expanded_assets in GitHub web fallback"
            );
            Vec::new()
        });

    let selected_asset =
        select_platform_asset(&assets, std::env::consts::OS, std::env::consts::ARCH);
    let prerelease = latest_ver.is_prerelease();

    Ok(UpdateCheckResult::UpdateAvailable(Box::new(ReleaseInfo {
        tag_name: entry.tag_name,
        version: latest_ver,
        name: entry.title,
        body: entry.body,
        html_url: entry.html_url,
        published_at: entry.published_at,
        prerelease,
        asset: selected_asset,
    })))
}

async fn resolve_latest_stable_via_web(
    client: &reqwest::Client,
    web_base: &str,
    options: &UpdateCheckOptions,
) -> Result<Option<(SemVer, AtomReleaseEntry)>> {
    let url = format!(
        "{web_base}/{}/{}/releases/latest",
        options.owner, options.repo
    );
    let response = match client
        .get(&url)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
    {
        Ok(resp) => resp,
        Err(err) => {
            return Err(CoreError::Mirror {
                url,
                detail: err.without_url().to_string(),
            });
        }
    };

    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        return Err(CoreError::Mirror {
            url,
            detail: format!("GitHub web endpoint returned HTTP {}", status.as_u16()),
        });
    }

    let dto: LatestReleaseWebDto =
        response
            .json()
            .await
            .map_err(|err| CoreError::InvalidMetadata {
                detail: format!("failed to parse GitHub latest release JSON: {err}"),
            })?;

    let tag_name = dto.tag_name.trim().to_owned();
    let Some(version) = SemVer::parse(&tag_name) else {
        return Ok(None);
    };

    let html_url = format!(
        "{web_base}/{}/{}/releases/tag/{tag_name}",
        options.owner, options.repo
    );

    // 尝试从 Atom 订阅补充标题、发布时间与更新日志，失败时优雅回退为仅包含标签名。
    let atom_match = fetch_atom_entries(client, web_base, options)
        .await
        .ok()
        .and_then(|entries| entries.into_iter().find(|e| e.tag_name == tag_name));

    let entry = atom_match.unwrap_or_else(|| AtomReleaseEntry {
        title: tag_name.clone(),
        tag_name,
        published_at: None,
        body: String::new(),
        html_url,
    });

    Ok(Some((version, entry)))
}

async fn resolve_latest_via_atom(
    client: &reqwest::Client,
    web_base: &str,
    options: &UpdateCheckOptions,
) -> Result<Option<(SemVer, AtomReleaseEntry)>> {
    let entries = fetch_atom_entries(client, web_base, options).await?;
    let best = entries
        .into_iter()
        .filter_map(|entry| {
            let version = SemVer::parse(&entry.tag_name)?;
            if !options.include_prerelease && version.is_prerelease() {
                return None;
            }
            Some((version, entry))
        })
        .max_by(|(va, _), (vb, _)| va.cmp(vb));
    Ok(best)
}

async fn fetch_atom_entries(
    client: &reqwest::Client,
    web_base: &str,
    options: &UpdateCheckOptions,
) -> Result<Vec<AtomReleaseEntry>> {
    let url = format!(
        "{web_base}/{}/{}/releases.atom",
        options.owner, options.repo
    );
    let response = match client
        .get(&url)
        .header(
            reqwest::header::ACCEPT,
            "application/atom+xml, application/xml",
        )
        .send()
        .await
    {
        Ok(resp) => resp,
        Err(err) => {
            return Err(CoreError::Mirror {
                url,
                detail: err.without_url().to_string(),
            });
        }
    };

    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(Vec::new());
    }
    if !status.is_success() {
        return Err(CoreError::Mirror {
            url,
            detail: format!("GitHub releases Atom returned HTTP {}", status.as_u16()),
        });
    }

    let xml = response
        .text()
        .await
        .map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to read GitHub releases Atom body: {err}"),
        })?;
    Ok(parse_releases_atom(
        &xml,
        web_base,
        &options.owner,
        &options.repo,
    ))
}

async fn fetch_expanded_assets(
    client: &reqwest::Client,
    web_base: &str,
    options: &UpdateCheckOptions,
    tag_name: &str,
) -> Result<Vec<ReleaseAsset>> {
    let url = format!(
        "{web_base}/{}/{}/releases/expanded_assets/{tag_name}",
        options.owner, options.repo
    );
    let response = match client
        .get(&url)
        .header(reqwest::header::ACCEPT, "text/html")
        .send()
        .await
    {
        Ok(resp) => resp,
        Err(err) => {
            return Err(CoreError::Mirror {
                url,
                detail: err.without_url().to_string(),
            });
        }
    };

    let status = response.status();
    if !status.is_success() {
        return Err(CoreError::Mirror {
            url,
            detail: format!("GitHub expanded_assets returned HTTP {}", status.as_u16()),
        });
    }

    let html = response
        .text()
        .await
        .map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to read GitHub expanded_assets body: {err}"),
        })?;
    Ok(parse_expanded_assets(&html, web_base))
}
