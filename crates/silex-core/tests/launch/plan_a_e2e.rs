//! 方案 A 端到端闭环集成测试：`wiremock` 共享资产安装 -> 自动初始化独立实例 ->
//! 方案 A 启动参数构造 -> 模拟子进程运行与游玩时长/最后游玩时间回写。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha1::{Digest, Sha1};
use silex_core::auth::{AccountKind, AccountSummary};
use silex_core::game::launch::{
    DEFAULT_LOG_CHANNEL_CAPACITY, LaunchAuthContext, LaunchOptions, LogSanitizer,
    build_launch_command, resolve_instance_game_dir, resolve_instance_natives_dir,
    spawn_managed_instance_process,
};
use silex_core::game::minecraft::{
    InstallOptions, OsArch, OsName, RuleContext, VanillaInstaller, VersionMetadata,
};
use silex_core::instance::InstanceManager;
use silex_core::platform::config::StorageLayout;
use silex_core::platform::java::{JavaArch, JavaInstallation};
use silex_core::platform::net::{
    DownloaderConfig, HttpClientOptions, MirrorProvider, ResourceKind, build_http_client,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct MockMirrorProvider {
    base_url: String,
}

impl MirrorProvider for MockMirrorProvider {
    fn resolve_candidates(
        &self,
        _kind: ResourceKind,
        official_url: &str,
    ) -> silex_core::Result<Vec<String>> {
        if let Some(rest) = official_url.strip_prefix("https://resources.download.minecraft.net") {
            return Ok(vec![format!("{}/assets{rest}", self.base_url)]);
        }
        Ok(vec![official_url.to_owned()])
    }
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> silex_core::Result<Self> {
        let dir = std::env::temp_dir().join(format!("silex-{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).map_err(|source| silex_core::CoreError::Io {
            path: dir.clone(),
            source,
        })?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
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
async fn plan_a_install_launch_args_and_playtime_writeback_e2e() -> silex_core::Result<()> {
    let server = MockServer::start().await;
    let base = server.uri();

    let client_bytes = b"plan-a-client-jar";
    let client_sha1 = sha1_hex(client_bytes);
    let lib_bytes = b"plan-a-core-lib";
    let lib_sha1 = sha1_hex(lib_bytes);
    let asset_bytes = b"plan-a-lang-file";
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
                }}
            }}
        }}"#,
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
                "url": "{base}/indexes/19.json"
            }},
            "downloads": {{
                "client": {{
                    "sha1": "{client_sha1}",
                    "size": {},
                    "url": "{base}/client/1.21.4.jar"
                }}
            }},
            "arguments": {{
                "jvm": ["-Djava.library.path=${{natives_directory}}", "-cp", "${{classpath}}"],
                "game": [
                    "--username", "${{auth_player_name}}",
                    "--gameDir", "${{game_directory}}",
                    "--assetsDir", "${{assets_root}}"
                ]
            }},
            "libraries": [
                {{
                    "name": "com.example:core:1.0.0",
                    "downloads": {{
                        "artifact": {{
                            "path": "com/example/core/1.0.0/core-1.0.0.jar",
                            "sha1": "{lib_sha1}",
                            "size": {},
                            "url": "{base}/libs/core-1.0.0.jar"
                        }}
                    }}
                }}
            ]
        }}"#,
        asset_index_json.len(),
        client_bytes.len(),
        lib_bytes.len()
    );
    let version_sha1 = sha1_hex(version_json.as_bytes());

    let manifest_json = format!(
        r#"{{
            "latest": {{ "release": "1.21.4", "snapshot": "1.21.4" }},
            "versions": [
                {{
                    "id": "1.21.4",
                    "type": "release",
                    "url": "{base}/versions/1.21.4.json",
                    "time": "2024-12-03T10:12:57+00:00",
                    "releaseTime": "2024-12-03T10:12:57+00:00",
                    "sha1": "{version_sha1}"
                }}
            ]
        }}"#
    );

    Mock::given(method("GET"))
        .and(path("/manifest.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(manifest_json))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/versions/1.21.4.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(version_json))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/client/1.21.4.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(client_bytes.as_slice()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/libs/core-1.0.0.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(lib_bytes.as_slice()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/indexes/19.json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(asset_index_json))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/assets/{asset_prefix}/{asset_sha1}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(asset_bytes.as_slice()))
        .mount(&server)
        .await;

    // 1. 方案 A 安装：资产落盘至 shared/，实例自动初始化至 instances/<id>/
    let guard = TempDirGuard::new("plan-a-e2e")?;
    let layout = StorageLayout::new(guard.path());
    let client = build_http_client(&HttpClientOptions::default())?;
    let mirror = std::sync::Arc::new(MockMirrorProvider { base_url: base });
    let installer = VanillaInstaller::new(
        client,
        mirror,
        DownloaderConfig {
            max_concurrency: 4,
            max_retries: 0,
            initial_backoff: Duration::from_millis(1),
            ..DownloaderConfig::default()
        },
    )?;

    let rule_ctx = RuleContext::for_platform(OsName::Windows, OsArch::X64);
    let install_opts = InstallOptions::for_storage(layout.clone())
        .with_instance_name("Plan A Survival")
        .with_manifest_url(format!("{}/manifest.json", server.uri()))
        .with_rule_context(rule_ctx.clone());

    let report = installer
        .install_version("1.21.4", &install_opts, CancellationToken::new(), None)
        .await?;

    assert!(
        report
            .version_json_path
            .starts_with(layout.shared_versions_dir())
    );
    assert!(
        layout
            .shared_libraries_dir()
            .join("com/example/core/1.0.0/core-1.0.0.jar")
            .is_file()
    );
    assert!(
        layout
            .shared_assets_dir()
            .join("objects")
            .join(asset_prefix)
            .join(&asset_sha1)
            .is_file()
    );

    let Some(record) = report.instance else {
        return Err(silex_core::CoreError::InvalidConfig {
            detail: "expected auto-initialized instance in InstallReport".to_owned(),
        });
    };
    assert_eq!(record.manifest.name, "Plan A Survival");
    assert_eq!(record.manifest.mc_version, "1.21.4");
    assert_eq!(
        record.instance_dir,
        resolve_instance_game_dir(&layout, &record.manifest.id)
    );
    assert_eq!(
        record.natives_dir(),
        resolve_instance_natives_dir(&layout, &record.manifest.id)
    );

    // 2. 方案 A 启动参数构造校验
    let version_meta = VersionMetadata::load_from_file(&report.version_json_path)?;
    let java = JavaInstallation {
        executable: PathBuf::from(if cfg!(windows) { "cmd.exe" } else { "sh" }),
        raw_version: "21.0.5".to_owned(),
        major_version: 21,
        arch: JavaArch::X64,
        vendor: Some("Test".to_owned()),
    };
    let auth = LaunchAuthContext {
        account: AccountSummary {
            record_id: Uuid::new_v4(),
            kind: AccountKind::Offline,
            username: "Steve".to_owned(),
            profile_uuid: Uuid::new_v4(),
            skin_url: None,
            token_expires_at: None,
            offline_skin_id: None,
            offline_skin_variant: None,
        },
        access_token: None,
        authlib_injector: None,
    };

    let launch_opts = LaunchOptions::for_instance(
        &layout,
        &record,
        version_meta,
        java,
        auth,
        rule_ctx,
        "0.2.0-alpha",
    )?;
    let launch_cmd = build_launch_command(&launch_opts)?;

    assert_eq!(launch_cmd.working_dir(), record.instance_dir.as_path());
    let args = launch_cmd.sanitized_args();
    let expected_game_dir = record.instance_dir.to_string_lossy().into_owned();
    let expected_natives = format!("-Djava.library.path={}", record.natives_dir().display());
    let expected_assets = layout.shared_assets_dir().to_string_lossy().into_owned();
    assert!(args.contains(&expected_game_dir));
    assert!(args.contains(&expected_natives));
    assert!(args.contains(&expected_assets));

    // 3. 模拟运行并验证游玩时长与最后游玩时间回写
    let (program, cmd_args) = shell_sleep_command();
    let manager = InstanceManager::new(layout.clone());
    let mut spawned = spawn_managed_instance_process(
        &program,
        &cmd_args,
        launch_cmd.working_dir(),
        LogSanitizer::new(),
        manager.clone(),
        &record.manifest.id,
        DEFAULT_LOG_CHANNEL_CAPACITY,
    )?;

    let mut saw_log = false;
    while let Some(ev) = spawned.logs.recv().await {
        if ev.message.contains("plan-a-session-ok") {
            saw_log = true;
        }
    }
    let exit = spawned.handle.wait().await?;
    assert!(exit.success);
    assert!(saw_log);

    let reloaded = manager.get(&record.manifest.id)?;
    assert!(reloaded.manifest.last_played_at.is_some());
    assert!(
        reloaded.manifest.play_time_secs >= 1,
        "expected play_time_secs >= 1, got {}",
        reloaded.manifest.play_time_secs
    );
    Ok(())
}

/// 构造跨平台短时睡眠约 1.1 秒并输出标记日志的测试命令。
fn shell_sleep_command() -> (PathBuf, Vec<String>) {
    #[cfg(windows)]
    {
        (
            PathBuf::from("powershell.exe"),
            vec![
                "-NoProfile".to_owned(),
                "-NonInteractive".to_owned(),
                "-Command".to_owned(),
                "Start-Sleep -Milliseconds 1100; [Console]::Out.WriteLine('[main/INFO]: plan-a-session-ok')"
                    .to_owned(),
            ],
        )
    }
    #[cfg(not(windows))]
    {
        (
            PathBuf::from("sh"),
            vec![
                "-c".to_owned(),
                "sleep 1; echo '[main/INFO]: plan-a-session-ok'".to_owned(),
            ],
        )
    }
}
