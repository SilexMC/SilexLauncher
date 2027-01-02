//! 更新检查器与 GitHub 网页端降级逻辑单元测试。

use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::github::{
    ReleaseAsset, UpdateCheckOptions, UpdateCheckResult, check_github_release, parse_sha256_digest,
    select_platform_asset,
};
use super::html_parse::{html_to_markdown, parse_expanded_assets};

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
    assert_eq!(picked.name, "silex-app-windows-x64.zip");

    // 仅存在裸 .exe 时应正确回退至 .exe
    let exe_only: Vec<_> = assets
        .into_iter()
        .filter(|a| !a.name.ends_with(".zip"))
        .collect();
    let fallback = select_platform_asset(&exe_only, "windows", "x86_64").unwrap();
    assert_eq!(fallback.name, "silex-app-windows-x64.exe");
}

#[test]
fn prefers_appimage_over_zip_on_linux_x64() {
    let assets = vec![
        ReleaseAsset {
            name: "SilexLauncher-v1.8.0-linux-x64.zip".to_owned(),
            download_url: "https://example.invalid/linux.zip".to_owned(),
            size: 100,
            sha256: None,
        },
        ReleaseAsset {
            name: "SilexLauncher-v1.8.0-linux-x64.AppImage".to_owned(),
            download_url: "https://example.invalid/linux.appimage".to_owned(),
            size: 100,
            sha256: None,
        },
    ];

    let picked = select_platform_asset(&assets, "linux", "x86_64").unwrap();
    assert_eq!(picked.name, "SilexLauncher-v1.8.0-linux-x64.AppImage");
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

#[test]
fn parses_expanded_assets_html_with_sha256() {
    let html = r#"
<ul>
  <li class="Box-row">
    <a href="/SilexMC/SilexLauncher/releases/download/v1.2.0/SHA256SUMS.txt">SHA256SUMS.txt</a>
    <span>sha256:b369de3b54b241e5b2edd2c9daf92a593652ed8b6df7a5243371d05983bbab66</span>
  </li>
  <li class="Box-row">
    <a href="/SilexMC/SilexLauncher/releases/download/v1.2.0/SilexLauncher-v1.2.0-windows-x64.exe">SilexLauncher-v1.2.0-windows-x64.exe</a>
    <span>sha256:e886da61e27c6f06a23925fdc8561ba44a3a8f6f8a50c5c88da071ccb8a46fee</span>
  </li>
</ul>
"#;

    let assets = parse_expanded_assets(html, "https://github.com");
    assert_eq!(assets.len(), 2);
    assert_eq!(assets[1].name, "SilexLauncher-v1.2.0-windows-x64.exe");
    assert_eq!(
        assets[1].download_url,
        "https://github.com/SilexMC/SilexLauncher/releases/download/v1.2.0/SilexLauncher-v1.2.0-windows-x64.exe"
    );
    assert_eq!(assets[1].size, 0);
    assert_eq!(
        assets[1].sha256.as_deref(),
        Some("e886da61e27c6f06a23925fdc8561ba44a3a8f6f8a50c5c88da071ccb8a46fee")
    );
}

#[test]
fn converts_atom_html_notes_to_markdown() {
    let html = r#"<h2>[1.2.0]</h2><ul><li><strong>app</strong>: 修复设置保存 (<a href="https://github.com/SilexMC/SilexLauncher/commit/abc1234">abc1234</a>)</li><li>支持 <code>Markdown</code> 渲染</li></ul>"#;
    assert_eq!(
        html_to_markdown(html),
        "## [1.2.0]\n\n- **app**: 修复设置保存 ([abc1234](https://github.com/SilexMC/SilexLauncher/commit/abc1234))\n- 支持 `Markdown` 渲染"
    );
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

    let client = reqwest::Client::default();

    // 不含预发布：0.1.0 相比 0.1.0 已是最新
    let opts_stable = UpdateCheckOptions {
        api_base: server.uri(),
        web_base: server.uri(),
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

#[tokio::test]
async fn falls_back_to_github_web_when_api_returns_403_rate_limit() {
    let server = MockServer::start().await;

    // 模拟 api.github.com 触发 403 rate limit exceeded
    Mock::given(method("GET"))
        .and(path("/repos/SilexMC/SilexLauncher/releases"))
        .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
            "message": "API rate limit exceeded"
        })))
        .mount(&server)
        .await;

    // 模拟 github.com/releases/latest JSON 端点
    Mock::given(method("GET"))
        .and(path("/SilexMC/SilexLauncher/releases/latest"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "tag_name": "v1.2.0"
        })))
        .mount(&server)
        .await;

    // 模拟 releases.atom 订阅
    let atom = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <entry>
    <id>tag:github.com,2008:Repository/1/v1.3.0-beta.1</id>
    <updated>2026-12-28T00:00:00Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/SilexMC/SilexLauncher/releases/tag/v1.3.0-beta.1"/>
    <title>SilexLauncher v1.3.0 Beta 1</title>
    <content type="html">&lt;p&gt;Beta preview&lt;/p&gt;</content>
  </entry>
  <entry>
    <id>tag:github.com,2008:Repository/1/v1.2.0</id>
    <updated>2026-12-27T15:25:55Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/SilexMC/SilexLauncher/releases/tag/v1.2.0"/>
    <title>SilexLauncher v1.2.0</title>
    <content type="html">&lt;h2&gt;[1.2.0]&lt;/h2&gt;&lt;ul&gt;&lt;li&gt;修复检查更新 403 限流&lt;/li&gt;&lt;/ul&gt;</content>
  </entry>
</feed>"#;
    Mock::given(method("GET"))
        .and(path("/SilexMC/SilexLauncher/releases.atom"))
        .respond_with(ResponseTemplate::new(200).set_body_string(atom))
        .mount(&server)
        .await;

    // 模拟 expanded_assets HTML 片段（覆盖三平台常见资产）
    let assets_html = r#"<ul>
<li>
  <a href="/SilexMC/SilexLauncher/releases/download/v1.2.0/SilexLauncher-v1.2.0-windows-x64.exe">exe</a>
  <span>sha256:e886da61e27c6f06a23925fdc8561ba44a3a8f6f8a50c5c88da071ccb8a46fee</span>
</li>
<li>
  <a href="/SilexMC/SilexLauncher/releases/download/v1.2.0/SilexLauncher-v1.2.0-macos-arm64.dmg">dmg</a>
  <span>sha256:f952fce7d989b2f8793adce7cf5729da11521b4bc03c277afe757c4defc983d2</span>
</li>
<li>
  <a href="/SilexMC/SilexLauncher/releases/download/v1.2.0/SilexLauncher-v1.2.0-linux-x64.AppImage">appimage</a>
  <span>sha256:be09fc51a23f04d8cc997b3cb88c4bfade552894c6d3fba94c78ffdbafdd50b6</span>
</li>
</ul>"#;
    Mock::given(method("GET"))
        .and(path(
            "/SilexMC/SilexLauncher/releases/expanded_assets/v1.2.0",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_string(assets_html))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path(
            "/SilexMC/SilexLauncher/releases/expanded_assets/v1.3.0-beta.1",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_string("<ul></ul>"))
        .mount(&server)
        .await;

    let client = reqwest::Client::default();

    // 1. 稳定版降级：1.0.0 -> 发现 v1.2.0，并提取出更新日志与当前平台资产
    let opts_stable = UpdateCheckOptions {
        api_base: server.uri(),
        web_base: server.uri(),
        owner: "SilexMC".to_owned(),
        repo: "SilexLauncher".to_owned(),
        current_version: "1.0.0".to_owned(),
        include_prerelease: false,
    };
    let res = check_github_release(&client, &opts_stable).await.unwrap();
    match res {
        UpdateCheckResult::UpdateAvailable(info) => {
            assert_eq!(info.tag_name, "v1.2.0");
            assert_eq!(info.name, "SilexLauncher v1.2.0");
            assert!(!info.prerelease);
            assert!(info.body.contains("修复检查更新 403 限流"));
            if matches!(
                (std::env::consts::OS, std::env::consts::ARCH),
                ("windows", "x86_64") | ("macos", "aarch64") | ("linux", "x86_64")
            ) {
                let asset = info.asset.as_ref().expect("platform asset should match");
                assert!(asset.sha256.is_some());
                assert!(asset.download_url.starts_with(&server.uri()));
            }
        }
        other => panic!("expected UpdateAvailable, got {other:?}"),
    }

    // 2. 已是最新：1.2.0 -> UpToDate
    let opts_latest = UpdateCheckOptions {
        current_version: "1.2.0".to_owned(),
        ..opts_stable.clone()
    };
    let res_latest = check_github_release(&client, &opts_latest).await.unwrap();
    assert_eq!(
        res_latest,
        UpdateCheckResult::UpToDate {
            latest_tag: "v1.2.0".to_owned()
        }
    );

    // 3. 包含预发布：经 Atom 发现 v1.3.0-beta.1
    let opts_pre = UpdateCheckOptions {
        include_prerelease: true,
        ..opts_stable
    };
    let res_pre = check_github_release(&client, &opts_pre).await.unwrap();
    match res_pre {
        UpdateCheckResult::UpdateAvailable(info) => {
            assert_eq!(info.tag_name, "v1.3.0-beta.1");
            assert!(info.prerelease);
            assert!(info.body.contains("Beta preview"));
        }
        other => panic!("expected UpdateAvailable, got {other:?}"),
    }
}
