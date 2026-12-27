//! GitHub Releases 检查更新与平台资产匹配逻辑。

use serde::Deserialize;

use crate::error::{CoreError, Result};
use crate::platform::updater::version::SemVer;

/// 默认 GitHub 仓库所有者。
pub const DEFAULT_GITHUB_OWNER: &str = "SilexMC";

/// 默认 GitHub 仓库名称。
pub const DEFAULT_GITHUB_REPO: &str = "SilexLauncher";

/// 默认 GitHub Releases API 根地址。
const DEFAULT_GITHUB_API_BASE: &str = "https://api.github.com";

/// GitHub Release 单个附件资产信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAsset {
    /// 资产文件名（如 `silex-app-windows-x64.exe`）。
    pub name: String,
    /// 直链下载地址（`browser_download_url`）。
    pub download_url: String,
    /// 文件大小（字节）。
    pub size: u64,
    /// 可选 SHA-256 小写十六进制摘要（由 GitHub Releases API `digest` 字段提取）。
    pub sha256: Option<String>,
}

/// 单个 GitHub Release 的结构化摘要。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    /// Git 标签名（如 `v0.2.0`）。
    pub tag_name: String,
    /// 解析后的语义版本号。
    pub version: SemVer,
    /// 发布标题（为空时回退至 `tag_name`）。
    pub name: String,
    /// 更新说明正文（Markdown 原文）。
    pub body: String,
    /// GitHub 网页版发布页链接。
    pub html_url: String,
    /// 发布时间（ISO 8601 字符串）。
    pub published_at: Option<String>,
    /// 是否为预发布版本（Prerelease）。
    pub prerelease: bool,
    /// 自动匹配到的当前平台最佳下载资产（若无则为 `None`，此时引导用户前往网页手动下载）。
    pub asset: Option<ReleaseAsset>,
}

/// 检查更新请求选项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateCheckOptions {
    /// GitHub API 根地址（默认 `https://api.github.com`，测试可覆写为 wiremock 地址）。
    pub api_base: String,
    /// GitHub 仓库所有者。
    pub owner: String,
    /// GitHub 仓库名称。
    pub repo: String,
    /// 当前运行的版本号字符串（通常来自 `env!("CARGO_PKG_VERSION")`）。
    pub current_version: String,
    /// 是否包含预发布版本（Prerelease）。
    pub include_prerelease: bool,
}

impl UpdateCheckOptions {
    /// 使用默认 SilexLauncher 仓库与指定当前版本构造检查选项。
    pub fn for_current_version(
        current_version: impl Into<String>,
        include_prerelease: bool,
    ) -> Self {
        Self {
            api_base: DEFAULT_GITHUB_API_BASE.to_owned(),
            owner: DEFAULT_GITHUB_OWNER.to_owned(),
            repo: DEFAULT_GITHUB_REPO.to_owned(),
            current_version: current_version.into(),
            include_prerelease,
        }
    }
}

/// 手动检查更新的结果分类。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckResult {
    /// 检测到高于当前版本的新发布。
    UpdateAvailable(Box<ReleaseInfo>),
    /// 当前已是最新可用版本（附带远端最高版本号，便于界面展示）。
    UpToDate {
        /// 远端最新可用版本的标签名。
        latest_tag: String,
    },
    /// 仓库目前没有任何符合条件的公开 Release。
    NoReleases,
}

#[derive(Debug, Deserialize)]
struct GitHubReleaseDto {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    html_url: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GitHubAssetDto>,
}

#[derive(Debug, Deserialize)]
struct GitHubAssetDto {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

/// 向 GitHub Releases API 查询最新可用版本，并与当前版本进行 SemVer 比较。
///
/// 仅在用户主动触发检查时调用，不会在后台静默轮询。
pub async fn check_github_release(
    client: &reqwest::Client,
    options: &UpdateCheckOptions,
) -> Result<UpdateCheckResult> {
    let current =
        SemVer::parse(&options.current_version).ok_or_else(|| CoreError::InvalidConfig {
            detail: format!("invalid current version: {}", options.current_version),
        })?;

    let api_base = options.api_base.trim_end_matches('/');
    let url = format!(
        "{api_base}/repos/{}/{}/releases?per_page=20",
        options.owner, options.repo
    );

    let response = client
        .get(&url)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .map_err(|err| CoreError::Mirror {
            url: url.clone(),
            detail: err.without_url().to_string(),
        })?;

    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(UpdateCheckResult::NoReleases);
    }
    if !status.is_success() {
        return Err(CoreError::Mirror {
            url,
            detail: format!("GitHub API returned HTTP {}", status.as_u16()),
        });
    }

    let releases: Vec<GitHubReleaseDto> =
        response
            .json()
            .await
            .map_err(|err| CoreError::InvalidMetadata {
                detail: format!("failed to parse GitHub releases JSON: {err}"),
            })?;

    let best = releases
        .into_iter()
        .filter(|rel| !rel.draft)
        .filter(|rel| options.include_prerelease || !rel.prerelease)
        .filter_map(|rel| {
            let version = SemVer::parse(&rel.tag_name)?;
            if !options.include_prerelease && version.is_prerelease() {
                return None;
            }
            Some((version, rel))
        })
        .max_by(|(va, _), (vb, _)| va.cmp(vb));

    let Some((latest_ver, dto)) = best else {
        return Ok(UpdateCheckResult::NoReleases);
    };

    if latest_ver <= current {
        return Ok(UpdateCheckResult::UpToDate {
            latest_tag: dto.tag_name,
        });
    }

    let assets: Vec<ReleaseAsset> = dto
        .assets
        .into_iter()
        .map(|a| ReleaseAsset {
            sha256: parse_sha256_digest(a.digest.as_deref()),
            name: a.name,
            download_url: a.browser_download_url,
            size: a.size,
        })
        .collect();

    let selected_asset =
        select_platform_asset(&assets, std::env::consts::OS, std::env::consts::ARCH);
    let title = dto
        .name
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| dto.tag_name.clone());

    Ok(UpdateCheckResult::UpdateAvailable(Box::new(ReleaseInfo {
        tag_name: dto.tag_name,
        version: latest_ver,
        name: title,
        body: dto.body.unwrap_or_default(),
        html_url: dto.html_url,
        published_at: dto.published_at,
        prerelease: dto.prerelease,
        asset: selected_asset,
    })))
}

/// 从 GitHub API 的 `digest` 字段（如 `"sha256:abcdef..."`）中提取 64 位小写 SHA-256。
fn parse_sha256_digest(raw: Option<&str>) -> Option<String> {
    let value = raw?.trim();
    let hex = value
        .strip_prefix("sha256:")
        .or_else(|| value.strip_prefix("SHA256:"))?;
    if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

/// 根据目标操作系统与 CPU 架构从 Release 资产列表中评分挑选最合适的更新包。
pub fn select_platform_asset(
    assets: &[ReleaseAsset],
    target_os: &str,
    target_arch: &str,
) -> Option<ReleaseAsset> {
    assets
        .iter()
        .filter_map(|asset| {
            let score = score_asset_for_platform(&asset.name, target_os, target_arch)?;
            Some((score, asset))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, asset)| asset.clone())
}

fn score_asset_for_platform(name: &str, target_os: &str, target_arch: &str) -> Option<i32> {
    let lower = name.to_ascii_lowercase();

    // 排除校验和、签名、调试符号等非可执行资产。
    for ignored_ext in [
        ".sha256",
        ".sha512",
        ".sha1",
        ".md5",
        ".sig",
        ".asc",
        ".pdb",
        ".txt",
        ".json",
        ".blockmap",
    ] {
        if lower.ends_with(ignored_ext) {
            return None;
        }
    }

    let mut score = 0_i32;

    match target_os {
        "windows" => {
            if lower.contains("linux") || lower.contains("macos") || lower.contains("darwin") {
                return None;
            }
            if lower.ends_with(".exe") {
                // 优先直接单文件绿色版 .exe，略低于普通 exe 的是安装程序 setup/installer
                score += if lower.contains("setup") || lower.contains("installer") {
                    60
                } else {
                    100
                };
            } else if lower.ends_with(".zip") {
                score += 80;
            } else {
                return None;
            }
            if lower.contains("win") {
                score += 20;
            }
        }
        "macos" => {
            if lower.contains("win") || lower.contains("linux") {
                return None;
            }
            if lower.ends_with(".dmg") {
                score += 100;
            } else if lower.ends_with(".tar.gz") || lower.ends_with(".zip") {
                score += 80;
            } else {
                return None;
            }
            if lower.contains("mac") || lower.contains("darwin") || lower.contains("apple") {
                score += 20;
            }
        }
        "linux" => {
            if lower.contains("win") || lower.contains("macos") || lower.contains("darwin") {
                return None;
            }
            if lower.ends_with(".appimage") {
                score += 100;
            } else if lower.ends_with(".tar.gz") || lower.ends_with(".tar.xz") {
                score += 85;
            } else if lower.ends_with(".zip") {
                score += 70;
            } else {
                return None;
            }
            if lower.contains("linux") {
                score += 20;
            }
        }
        _ => return None,
    }

    // 架构匹配加分 / 跨架构排除
    let is_x64_name = lower.contains("x86_64") || lower.contains("x64") || lower.contains("amd64");
    let is_arm64_name = lower.contains("aarch64") || lower.contains("arm64");

    match target_arch {
        "x86_64" => {
            if is_arm64_name && !is_x64_name {
                return None;
            }
            if is_x64_name {
                score += 15;
            }
        }
        "aarch64" => {
            if is_x64_name && !is_arm64_name {
                return None;
            }
            if is_arm64_name {
                score += 15;
            }
        }
        _ => {}
    }

    if lower.contains("silex") {
        score += 10;
    }

    Some(score)
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::{
        ReleaseAsset, UpdateCheckOptions, UpdateCheckResult, check_github_release,
        parse_sha256_digest, select_platform_asset,
    };

    #[test]
    fn selects_best_windows_x64_asset() {
        let assets = vec![
            ReleaseAsset {
                name: "silex-app-windows-x64.exe.sha256".to_owned(),
                download_url: "https://example.invalid/sha".to_owned(),
                size: 64,
                sha256: None,
            },
            ReleaseAsset {
                name: "silex-app-windows-arm64.exe".to_owned(),
                download_url: "https://example.invalid/arm64".to_owned(),
                size: 100,
                sha256: None,
            },
            ReleaseAsset {
                name: "silex-app-windows-x64.zip".to_owned(),
                download_url: "https://example.invalid/zip".to_owned(),
                size: 100,
                sha256: None,
            },
            ReleaseAsset {
                name: "silex-app-windows-x64.exe".to_owned(),
                download_url: "https://example.invalid/exe".to_owned(),
                size: 100,
                sha256: None,
            },
        ];

        let picked = select_platform_asset(&assets, "windows", "x86_64").unwrap();
        assert_eq!(picked.name, "silex-app-windows-x64.exe");
    }

    #[test]
    fn parses_valid_sha256_digest_only() {
        let valid = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(
            parse_sha256_digest(Some(valid)).as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert!(parse_sha256_digest(Some("sha256:short")).is_none());
        assert!(parse_sha256_digest(Some("md5:1234")).is_none());
    }

    #[tokio::test]
    async fn checks_github_releases_respecting_prerelease_flag() {
        let server = MockServer::start().await;
        let payload = serde_json::json!([
            {
                "tag_name": "v0.2.0-beta.1",
                "name": "SilexLauncher v0.2.0 Beta 1",
                "body": "Beta changelog",
                "html_url": "https://github.com/SilexMC/SilexLauncher/releases/tag/v0.2.0-beta.1",
                "published_at": "2026-12-27T00:00:00Z",
                "draft": false,
                "prerelease": true,
                "assets": [
                    {
                        "name": "silex-app-windows-x64.exe",
                        "browser_download_url": "https://example.invalid/silex.exe",
                        "size": 123456
                    }
                ]
            },
            {
                "tag_name": "v0.1.0",
                "name": "SilexLauncher v0.1.0",
                "body": "Stable release",
                "html_url": "https://github.com/SilexMC/SilexLauncher/releases/tag/v0.1.0",
                "published_at": "2026-12-20T00:00:00Z",
                "draft": false,
                "prerelease": false,
                "assets": []
            }
        ]);

        Mock::given(method("GET"))
            .and(path("/repos/SilexMC/SilexLauncher/releases"))
            .respond_with(ResponseTemplate::new(200).set_body_json(payload))
            .mount(&server)
            .await;

        let client = reqwest::Client::new();

        // 不含预发布：0.1.0 相比 0.1.0 已是最新
        let opts_stable = UpdateCheckOptions {
            api_base: server.uri(),
            owner: "SilexMC".to_owned(),
            repo: "SilexLauncher".to_owned(),
            current_version: "0.1.0".to_owned(),
            include_prerelease: false,
        };
        let res_stable = check_github_release(&client, &opts_stable).await.unwrap();
        assert_eq!(
            res_stable,
            UpdateCheckResult::UpToDate {
                latest_tag: "v0.1.0".to_owned()
            }
        );

        // 包含预发布：发现 v0.2.0-beta.1
        let opts_pre = UpdateCheckOptions {
            include_prerelease: true,
            ..opts_stable
        };
        let res_pre = check_github_release(&client, &opts_pre).await.unwrap();
        match res_pre {
            UpdateCheckResult::UpdateAvailable(info) => {
                assert_eq!(info.tag_name, "v0.2.0-beta.1");
                assert!(info.prerelease);
            }
            other => panic!("expected UpdateAvailable, got {other:?}"),
        }
    }
}
