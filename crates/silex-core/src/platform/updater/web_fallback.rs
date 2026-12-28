//! GitHub Releases 网页端降级查询模块。
//!
//! 当未认证的 `api.github.com` 触发 HTTP 403 / 429 频率限制（常见于代理、校园网或共享出口 IP）时，
//! 自动回退至 `github.com` 网页公开端点（`releases/latest`、`releases.atom` 与 `releases/expanded_assets`），
//! 绕过每 IP 每小时 60 次的 REST API 配额限制，同时保留版本号比对、更新日志摘要与 SHA-256 校验能力。

use serde::Deserialize;

use crate::error::{CoreError, Result};
use crate::platform::updater::github::{
    ReleaseAsset, ReleaseInfo, UpdateCheckOptions, UpdateCheckResult, parse_sha256_digest,
    select_platform_asset,
};
use crate::platform::updater::version::SemVer;

#[derive(Debug, Deserialize)]
struct LatestReleaseWebDto {
    tag_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AtomReleaseEntry {
    pub(super) tag_name: String,
    pub(super) title: String,
    pub(super) published_at: Option<String>,
    pub(super) body: String,
    pub(super) html_url: String,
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
    let response = client
        .get(&url)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|err| CoreError::Mirror {
            url: url.clone(),
            detail: err.without_url().to_string(),
        })?;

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
    let response = client
        .get(&url)
        .header(
            reqwest::header::ACCEPT,
            "application/atom+xml, application/xml",
        )
        .send()
        .await
        .map_err(|err| CoreError::Mirror {
            url: url.clone(),
            detail: err.without_url().to_string(),
        })?;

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
    let response = client
        .get(&url)
        .header(reqwest::header::ACCEPT, "text/html")
        .send()
        .await
        .map_err(|err| CoreError::Mirror {
            url: url.clone(),
            detail: err.without_url().to_string(),
        })?;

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

/// 从 GitHub `releases.atom` XML 中解析发布条目列表。
pub(super) fn parse_releases_atom(
    xml: &str,
    web_base: &str,
    owner: &str,
    repo: &str,
) -> Vec<AtomReleaseEntry> {
    let mut entries = Vec::new();
    for raw_entry in xml.split("<entry>").skip(1) {
        let block = raw_entry.split("</entry>").next().unwrap_or(raw_entry);
        let href = extract_tag_href(block);
        let Some(tag_name) = href
            .as_deref()
            .and_then(|h| h.rsplit("/releases/tag/").next().filter(|s| !s.is_empty()))
            .map(str::to_owned)
        else {
            continue;
        };

        let title = extract_xml_element(block, "title")
            .map(|s| decode_xml_entities(s.trim()))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| tag_name.clone());
        let published_at = extract_xml_element(block, "updated")
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        let body = extract_xml_element(block, "content")
            .map(|raw| html_to_markdown(&decode_xml_entities(raw)))
            .unwrap_or_default();
        let html_url =
            href.unwrap_or_else(|| format!("{web_base}/{owner}/{repo}/releases/tag/{tag_name}"));

        entries.push(AtomReleaseEntry {
            tag_name,
            title,
            published_at,
            body,
            html_url,
        });
    }
    entries
}

/// 从 GitHub `releases/expanded_assets/<tag>` HTML 片段中提取附件下载链接与 SHA-256 摘要。
///
/// 网页片段仅提供人类可读的近似体积（如 `13.9 MB`），因此 `size` 置 `0`，
/// 下载阶段将自动采用响应头 `Content-Length` 并通过 `sha256` 校验完整性。
pub(super) fn parse_expanded_assets(html: &str, web_base: &str) -> Vec<ReleaseAsset> {
    let base = web_base.trim_end_matches('/');
    let mut assets = Vec::new();

    for item in html.split("<li").skip(1) {
        let block = item.split("</li>").next().unwrap_or(item);
        let Some(href) = extract_download_href(block) else {
            continue;
        };
        let Some(name) = href.rsplit('/').next().filter(|s| !s.is_empty()) else {
            continue;
        };
        let download_url = if href.starts_with("http://") || href.starts_with("https://") {
            href.to_owned()
        } else {
            format!("{base}{href}")
        };
        let sha256 = extract_sha256_in_block(block);

        assets.push(ReleaseAsset {
            name: name.to_owned(),
            download_url,
            size: 0,
            sha256,
        });
    }

    assets
}

fn extract_download_href(block: &str) -> Option<&str> {
    let mut rest = block;
    while let Some(pos) = rest.find("href=\"") {
        let after = &rest[pos + 6..];
        let end = after.find('"')?;
        let href = &after[..end];
        if href.contains("/releases/download/") {
            return Some(href);
        }
        rest = &after[end + 1..];
    }
    None
}

fn extract_tag_href(block: &str) -> Option<String> {
    let mut rest = block;
    while let Some(pos) = rest.find("href=\"") {
        let after = &rest[pos + 6..];
        let end = after.find('"')?;
        let href = &after[..end];
        if href.contains("/releases/tag/") {
            return Some(decode_xml_entities(href));
        }
        rest = &after[end + 1..];
    }
    None
}

fn extract_sha256_in_block(block: &str) -> Option<String> {
    let pos = block.find("sha256:")?;
    let candidate = block.get(pos..pos + 7 + 64)?;
    parse_sha256_digest(Some(candidate))
}

fn extract_xml_element<'a>(block: &'a str, tag: &str) -> Option<&'a str> {
    let open_prefix = format!("<{tag}");
    let start_tag = block.find(&open_prefix)?;
    let after_prefix = &block[start_tag + open_prefix.len()..];
    let gt_offset = after_prefix.find('>')?;
    let content_start = start_tag + open_prefix.len() + gt_offset + 1;
    let close_tag = format!("</{tag}>");
    let end_rel = block[content_start..].find(&close_tag)?;
    Some(&block[content_start..content_start + end_rel])
}

fn decode_xml_entities(input: &str) -> String {
    input
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// 将 Atom `<content type="html">` 转换为基础 Markdown，使降级通道与 API 返回保持一致的富文本渲染效果。
pub(super) fn html_to_markdown(html: &str) -> String {
    let with_links = convert_anchor_tags(html);
    let normalized = with_links
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("<h1>", "\n# ")
        .replace("</h1>", "\n\n")
        .replace("<h2>", "\n## ")
        .replace("</h2>", "\n\n")
        .replace("<h3>", "\n### ")
        .replace("</h3>", "\n\n")
        .replace("<h4>", "\n#### ")
        .replace("</h4>", "\n\n")
        .replace("<strong>", "**")
        .replace("</strong>", "**")
        .replace("<b>", "**")
        .replace("</b>", "**")
        .replace("<code>", "`")
        .replace("</code>", "`")
        .replace("<li>", "- ")
        .replace("</li>", "\n")
        .replace("</p>", "\n\n");

    let mut out = String::with_capacity(normalized.len());
    let mut in_tag = false;
    for ch in normalized.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }

    let mut lines = Vec::new();
    let mut prev_blank = false;
    for line in out.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !prev_blank && !lines.is_empty() {
                lines.push(String::new());
                prev_blank = true;
            }
        } else {
            lines.push(trimmed.to_owned());
            prev_blank = false;
        }
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines.join("\n")
}

/// 将 `<a href="URL">TEXT</a>` 转为 Markdown 链接 `[TEXT](URL)`。
fn convert_anchor_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find("<a ") {
        out.push_str(&rest[..start]);
        let after_a = &rest[start..];
        let Some(tag_end) = after_a.find('>') else {
            out.push_str(after_a);
            return out;
        };
        let open_tag = &after_a[..tag_end];
        let after_open = &after_a[tag_end + 1..];
        let Some(close_pos) = after_open.find("</a>") else {
            out.push_str(after_a);
            return out;
        };
        let inner = &after_open[..close_pos];
        let href = open_tag.find("href=\"").and_then(|pos| {
            let after_href = &open_tag[pos + 6..];
            let end = after_href.find('"')?;
            Some(&after_href[..end])
        });
        if let Some(url) = href.filter(|u| !u.is_empty()) {
            out.push('[');
            out.push_str(inner);
            out.push_str("](");
            out.push_str(url);
            out.push(')');
        } else {
            out.push_str(inner);
        }
        rest = &after_open[close_pos + 4..];
    }
    out.push_str(rest);
    out
}
