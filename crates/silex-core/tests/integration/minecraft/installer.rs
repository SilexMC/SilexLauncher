//! `VanillaInstaller` 端到端集成测试（使用 `wiremock` 模拟完整原版下载闭环）。

use std::fs;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha1::{Digest, Sha1};
use silex_core::CoreError;
use silex_core::minecraft::{
    InstallEvent, InstallOptions, OsArch, OsName, RuleContext, VanillaInstaller,
};
use silex_core::net::{
    DownloaderConfig, HttpClientOptions, MirrorProvider, ResourceKind, build_http_client,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// 将 Mojang 官方资源 URL 重定向至本地 `wiremock` 服务的测试用镜像源。
struct MockMirrorProvider {
    base_url: String,
}

impl MirrorProvider for MockMirrorProvider {
    fn resolve_candidates(
        &self,
        kind: ResourceKind,
        official_url: &str,
    ) -> silex_core::Result<Vec<String>> {
        if let Some(rest) = official_url.strip_prefix("https://resources.download.minecraft.net") {
            return Ok(vec![format!("{}/assets{rest}", self.base_url)]);
        }
        let _ = kind;
        Ok(vec![official_url.to_owned()])
    }
}

fn sha1_hex(data: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(data);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[tokio::test]
async fn installs_mini_vanilla_version_end_to_end_and_skips_on_second_run() -> silex_core::Result<()>
{
    let server = MockServer::start().await;
    let base = server.uri();

    let client_bytes = b"mini-minecraft-client-jar-payload";
    let client_sha1 = sha1_hex(client_bytes);

    let core_lib_bytes = b"mini-core-library-jar";
    let core_lib_sha1 = sha1_hex(core_lib_bytes);

    let win_native_bytes = b"mini-windows-natives-jar";
    let win_native_sha1 = sha1_hex(win_native_bytes);

    let asset_bytes = b"mini-lang-zh-cn-json-content";
    let asset_sha1 = sha1_hex(asset_bytes);
    let asset_prefix = &asset_sha1[..2];

    let asset_index_json = format!(
        r#"{{
            "virtual": false,
            "map_to_resources": false,
            "objects": {{
                "minecraft/lang/zh_cn.json": {{
                    "hash": "{asset_sha1}",
                    "size": {}
                }},
                "minecraft/lang/zh_cn_alias.json": {{
                    "hash": "{asset_sha1}",
                    "size": {}
                }}
            }}
        }}"#,
        asset_bytes.len(),
        asset_bytes.len()
    );
    let asset_index_sha1 = sha1_hex(asset_index_json.as_bytes());

    let version_json = format!(
        r#"{{
            "id": "1.21.4",
            "type": "release",
            "mainClass": "net.minecraft.client.main.Main",
            "javaVersion": {{ "component": "java-runtime-delta", "majorVersion": 21 }},
            "assetIndex": {{
                "id": "19",
                "sha1": "{asset_index_sha1}",
                "size": {},
                "url": "{base}/v1/packages/idx/19.json"
            }},
            "downloads": {{
                "client": {{
                    "sha1": "{client_sha1}",
                    "size": {},
                    "url": "{base}/v1/objects/client/client.jar"
                }}
            }},
            "libraries": [
                {{
                    "name": "com.example:core:1.0.0",
                    "downloads": {{
                        "artifact": {{
                            "path": "com/example/core/1.0.0/core-1.0.0.jar",
                            "sha1": "{core_lib_sha1}",
                            "size": {},
                            "url": "{base}/libraries/com/example/core/1.0.0/core-1.0.0.jar"
                        }}
                    }}
                }},
                {{
                    "name": "org.lwjgl:lwjgl:3.3.3:natives-windows",
                    "rules": [{{ "action": "allow", "os": {{ "name": "windows" }} }}],
                    "downloads": {{
                        "artifact": {{
                            "path": "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar",
                            "sha1": "{win_native_sha1}",
                            "size": {},
                            "url": "{base}/libraries/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar"
                        }}
                    }}
                }},
                {{
                    "name": "org.lwjgl:lwjgl:3.3.3:natives-macos",
                    "rules": [{{ "action": "allow", "os": {{ "name": "osx" }} }}],
                    "downloads": {{
                        "artifact": {{
                            "path": "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-macos.jar",
                            "sha1": "0000000000000000000000000000000000000000",
                            "size": 10,
                            "url": "{base}/libraries/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-macos.jar"
                        }}
                    }}
                }}
            ]
        }}"#,
        asset_index_json.len(),
        client_bytes.len(),
        core_lib_bytes.len(),
        win_native_bytes.len()
    );
    let version_json_sha1 = sha1_hex(version_json.as_bytes());

    let manifest_json = format!(
        r#"{{
            "latest": {{ "release": "1.21.4", "snapshot": "1.21.4" }},
            "versions": [
                {{
                    "id": "1.21.4",
                    "type": "release",
                    "url": "{base}/v1/packages/meta/1.21.4.json",
                    "time": "2024-12-03T10:12:57+00:00",
                    "releaseTime": "2024-12-03T10:12:57+00:00",
                    "sha1": "{version_json_sha1}"
                }}
            ]
        }}"#
    );

    Mock::given(method("GET"))
        .and(path("/mc/game/version_manifest_v2.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(manifest_json))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/packages/meta/1.21.4.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(version_json))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/packages/idx/19.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(asset_index_json))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/objects/client/client.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(client_bytes.to_vec()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/libraries/com/example/core/1.0.0/core-1.0.0.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(core_lib_bytes.to_vec()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/libraries/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(win_native_bytes.to_vec()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/assets/{asset_prefix}/{asset_sha1}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(asset_bytes.to_vec()))
        .mount(&server)
        .await;

    let temp_root = std::env::temp_dir().join(format!("silex-installer-test-{}", Uuid::new_v4()));
    let mc_dir = temp_root.join(".minecraft");
    let cache_path = temp_root.join("cache").join("version_manifest_v2.json");

    let client = build_http_client(&HttpClientOptions::default())?;
    let mirror: Arc<dyn MirrorProvider> = Arc::new(MockMirrorProvider {
        base_url: base.clone(),
    });
    let downloader_cfg = DownloaderConfig {
        max_concurrency: 4,
        max_retries: 1,
        initial_backoff: Duration::from_millis(5),
        max_backoff: Duration::from_millis(20),
        progress_min_interval: Duration::from_millis(5),
    };
    let installer = VanillaInstaller::new(client, mirror, downloader_cfg)?;

    let options = InstallOptions::new(&mc_dir)
        .with_rule_context(RuleContext::for_platform(OsName::Windows, OsArch::X64))
        .with_manifest_url(format!("{base}/mc/game/version_manifest_v2.json"))
        .with_manifest_cache_path(&cache_path);

    let stage_log: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));
    let stage_log_clone = Arc::clone(&stage_log);
    let progress = Arc::new(move |event: InstallEvent| {
        let tag = match event {
            InstallEvent::FetchingManifest => "manifest",
            InstallEvent::DownloadingVersionMetadata { .. } => "version_json",
            InstallEvent::DownloadingAssetIndex { .. } => "asset_index",
            InstallEvent::DownloadingFiles { .. } => "files",
            InstallEvent::DownloadProgress(_) => return,
            InstallEvent::Completed { .. } => "completed",
        };
        if let Ok(mut guard) = stage_log_clone.lock() {
            guard.push(tag);
        }
    });

    // 首次安装：应下载 client.jar + 2 个 Windows 库 + 1 个去重后的 asset object，共 4 个文件。
    let first_report = installer
        .install_version("1.21.4", &options, CancellationToken::new(), Some(progress))
        .await?;
    assert_eq!(first_report.version_id, "1.21.4");
    assert_eq!(first_report.total_files, 4);
    assert_eq!(first_report.downloaded_files, 4);
    assert_eq!(first_report.skipped_files, 0);
    assert_eq!(first_report.asset_index_id.as_deref(), Some("19"));
    assert!(first_report.version_json_path.is_file());
    assert!(mc_dir.join("versions/1.21.4/1.21.4.jar").is_file());
    assert!(
        mc_dir
            .join("libraries/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar")
            .is_file()
    );
    assert!(
        !mc_dir
            .join("libraries/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-macos.jar")
            .exists()
    );
    assert!(
        mc_dir
            .join("assets")
            .join("objects")
            .join(asset_prefix)
            .join(&asset_sha1)
            .is_file()
    );
    assert!(cache_path.is_file());

    if let Ok(guard) = stage_log.lock() {
        assert_eq!(
            *guard,
            vec![
                "manifest",
                "version_json",
                "asset_index",
                "files",
                "completed"
            ]
        );
    }

    // 二次安装：全部本地文件校验命中，应 100% 跳过。
    let second_report = installer
        .install_version("1.21.4", &options, CancellationToken::new(), None)
        .await?;
    assert_eq!(second_report.total_files, 4);
    assert_eq!(second_report.downloaded_files, 0);
    assert_eq!(second_report.skipped_files, 4);

    // 预取消令牌应立即返回 CoreError::Cancelled。
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let cancel_err = installer
        .install_version("1.21.4", &options, cancelled, None)
        .await;
    assert!(matches!(cancel_err, Err(CoreError::Cancelled)));

    let _ = fs::remove_dir_all(&temp_root);
    Ok(())
}
