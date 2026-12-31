//! Fabric Loader 安装器与镜像路由扩展端到端测试。

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use silex_core::auth::{AccountKind, AccountSummary};
use silex_core::config::{ProxyConfig, StorageLayout};
use silex_core::error::{CoreError, Result};
use silex_core::instance::{CreateInstanceRequest, InstanceManager, LoaderKind};
use silex_core::java::{JavaArch, JavaInstallation};
use silex_core::launch::{LaunchAuthContext, LaunchOptions, build_launch_command};
use silex_core::loader::{
    FabricInstallEvent, FabricInstallOptions, FabricInstaller, InstanceBinding,
};
use silex_core::minecraft::{OsArch, OsName, RuleContext, resolve_version_metadata};
use silex_core::net::{
    DefaultMirrorProvider, DownloaderConfig, MirrorPolicy, MirrorProvider, ResourceKind,
    build_http_client_for_proxy,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn new_temp_dir(label: &str) -> Result<TempDirGuard> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("silex-fabric-{label}-{nanos}"));
    fs::create_dir_all(&dir).map_err(|source| CoreError::Io {
        path: dir.clone(),
        source,
    })?;
    Ok(TempDirGuard(dir))
}

struct FallbackMirrorProvider {
    primary_base: String,
    secondary_base: String,
}

impl MirrorProvider for FallbackMirrorProvider {
    fn resolve_candidates(&self, _kind: ResourceKind, official_url: &str) -> Result<Vec<String>> {
        let parsed = url::Url::parse(official_url).map_err(|err| CoreError::InvalidConfig {
            detail: err.to_string(),
        })?;
        let suffix = parsed.path();
        Ok(vec![
            format!("{}{suffix}", self.primary_base.trim_end_matches('/')),
            format!("{}{suffix}", self.secondary_base.trim_end_matches('/')),
        ])
    }
}

struct DirectMockMirror;

impl MirrorProvider for DirectMockMirror {
    fn resolve_candidates(&self, _kind: ResourceKind, official_url: &str) -> Result<Vec<String>> {
        Ok(vec![official_url.to_owned()])
    }
}

const PARENT_1_21_4: &str = r#"{
    "id": "1.21.4",
    "type": "release",
    "mainClass": "net.minecraft.client.main.Main",
    "assets": "19",
    "javaVersion": { "majorVersion": 21 },
    "arguments": {
        "game": ["--username", "${auth_player_name}", "--version", "${version_name}"],
        "jvm": ["-Djava.library.path=${natives_directory}", "-cp", "${classpath}"]
    },
    "libraries": [
        { "name": "org.ow2.asm:asm:9.6" }
    ]
}"#;

#[test]
fn mirror_provider_rewrites_loader_metadata_and_libraries() -> Result<()> {
    let auto = DefaultMirrorProvider::new(MirrorPolicy::Auto);

    let fabric_meta = auto.resolve_candidates(
        ResourceKind::LoaderMetadata,
        "https://meta.fabricmc.net/v2/versions/loader/1.21.4",
    )?;
    assert_eq!(
        fabric_meta,
        vec![
            "https://bmclapi2.bangbang93.com/fabric-meta/v2/versions/loader/1.21.4",
            "https://meta.fabricmc.net/v2/versions/loader/1.21.4",
        ]
    );

    let fabric_lib = auto.resolve_candidates(
        ResourceKind::Library,
        "https://maven.fabricmc.net/net/fabricmc/fabric-loader/0.16.10/fabric-loader-0.16.10.jar",
    )?;
    assert_eq!(
        fabric_lib,
        vec![
            "https://bmclapi2.bangbang93.com/maven/net/fabricmc/fabric-loader/0.16.10/fabric-loader-0.16.10.jar",
            "https://maven.fabricmc.net/net/fabricmc/fabric-loader/0.16.10/fabric-loader-0.16.10.jar",
        ]
    );

    let neoforge_meta = auto.resolve_candidates(
        ResourceKind::LoaderMetadata,
        "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge",
    )?;
    assert_eq!(
        neoforge_meta,
        vec![
            "https://bmclapi2.bangbang93.com/neoforge/meta/api/maven/versions/releases/net/neoforged/neoforge",
            "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge",
        ]
    );

    let neoforge_lib = auto.resolve_candidates(
        ResourceKind::Library,
        "https://maven.neoforged.net/releases/net/neoforged/neoforge/21.1.90/neoforge-21.1.90-installer.jar",
    )?;
    assert_eq!(
        neoforge_lib,
        vec![
            "https://bmclapi2.bangbang93.com/maven/net/neoforged/neoforge/21.1.90/neoforge-21.1.90-installer.jar",
            "https://maven.neoforged.net/releases/net/neoforged/neoforge/21.1.90/neoforge-21.1.90-installer.jar",
        ]
    );

    let forge_legacy = auto.resolve_candidates(
        ResourceKind::Library,
        "https://files.minecraftforge.net/maven/net/minecraftforge/forge/1.12.2-14.23.5.2860/forge-1.12.2-14.23.5.2860-installer.jar",
    )?;
    assert_eq!(
        forge_legacy[0],
        "https://bmclapi2.bangbang93.com/maven/net/minecraftforge/forge/1.12.2-14.23.5.2860/forge-1.12.2-14.23.5.2860-installer.jar"
    );

    let official_only = DefaultMirrorProvider::new(MirrorPolicy::OfficialOnly);
    let single = official_only.resolve_candidates(
        ResourceKind::LoaderMetadata,
        "https://meta.fabricmc.net/v2/versions/loader/1.21.4",
    )?;
    assert_eq!(
        single,
        vec!["https://meta.fabricmc.net/v2/versions/loader/1.21.4"]
    );
    Ok(())
}

#[tokio::test]
async fn list_loaders_falls_back_from_failing_primary_mirror() -> Result<()> {
    let primary = MockServer::start().await;
    let secondary = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/v2/versions/loader/1.21.4"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&primary)
        .await;

    let body = r#"[
        {
            "loader": { "version": "0.16.10", "build": 10, "maven": "net.fabricmc:fabric-loader:0.16.10", "stable": true },
            "intermediary": { "version": "1.21.4", "maven": "net.fabricmc:intermediary:1.21.4", "stable": true }
        }
    ]"#;
    Mock::given(method("GET"))
        .and(path("/v2/versions/loader/1.21.4"))
        .respond_with(ResponseTemplate::new(200).set_body_string(body))
        .mount(&secondary)
        .await;

    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let mirror = Arc::new(FallbackMirrorProvider {
        primary_base: primary.uri(),
        secondary_base: secondary.uri(),
    });
    let installer = FabricInstaller::new(client, mirror, DownloaderConfig::default())?;
    let list = installer
        .list_loaders("1.21.4", Some(&primary.uri()), CancellationToken::new())
        .await?;

    assert_eq!(list.len(), 1);
    assert_eq!(list[0].loader.version, "0.16.10");
    assert!(list[0].loader.stable);
    Ok(())
}

#[tokio::test]
async fn install_fabric_downloads_libs_binds_instance_and_builds_launch_cmd() -> Result<()> {
    let temp = new_temp_dir("install")?;
    let layout = StorageLayout::new(&temp.0);
    let server = MockServer::start().await;
    let base = server.uri();

    // 预置父版本 1.21.4 元数据。
    let parent_json = layout
        .shared_versions_dir()
        .join("1.21.4")
        .join("1.21.4.json");
    if let Some(p) = parent_json.parent() {
        fs::create_dir_all(p).map_err(|source| CoreError::Io {
            path: p.to_path_buf(),
            source,
        })?;
    }
    fs::write(&parent_json, PARENT_1_21_4).map_err(|source| CoreError::Io {
        path: parent_json,
        source,
    })?;

    let profile_json = format!(
        r#"{{
            "id": "fabric-loader-0.16.10-1.21.4",
            "inheritsFrom": "1.21.4",
            "type": "release",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "arguments": {{ "game": [], "jvm": ["-DFabricMcEmu=net.minecraft.client.main.Main"] }},
            "libraries": [
                {{ "name": "net.fabricmc:fabric-loader:0.16.10", "url": "{base}/maven/" }},
                {{ "name": "org.ow2.asm:asm:9.7.1", "url": "{base}/maven/" }}
            ]
        }}"#
    );

    Mock::given(method("GET"))
        .and(path("/v2/versions/loader/1.21.4/0.16.10/profile/json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(profile_json))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/maven/net/fabricmc/fabric-loader/0.16.10/fabric-loader-0.16.10.jar",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"fake-fabric-loader".to_vec()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/maven/org/ow2/asm/asm/9.7.1/asm-9.7.1.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"fake-asm-971".to_vec()))
        .mount(&server)
        .await;

    let manager = InstanceManager::new(layout.clone());
    let inst = manager.create(CreateInstanceRequest::new("Fabric 测试", "1.21.4"))?;

    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let installer = FabricInstaller::new(
        client,
        Arc::new(DirectMockMirror),
        DownloaderConfig::default(),
    )?;
    let rule_ctx = RuleContext::for_platform(OsName::Windows, OsArch::X64);
    let opts = FabricInstallOptions::for_storage(&layout, rule_ctx.clone())
        .with_meta_base_url(&base)
        .with_instance_binding(InstanceBinding::new(layout.clone(), &inst.manifest.id));

    let events: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));
    let events_cb = Arc::clone(&events);
    let progress = Arc::new(move |ev: FabricInstallEvent| {
        let label = match ev {
            FabricInstallEvent::FetchingProfile { .. } => "FetchingProfile",
            FabricInstallEvent::DownloadingLibraries { .. } => "DownloadingLibraries",
            FabricInstallEvent::WritingVersionMetadata { .. } => "WritingVersionMetadata",
            FabricInstallEvent::Completed { .. } => "Completed",
            FabricInstallEvent::DownloadProgress(_) => return,
        };
        events_cb
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(label);
    });

    let report = installer
        .install(
            "1.21.4",
            "0.16.10",
            &opts,
            CancellationToken::new(),
            Some(progress),
        )
        .await?;

    let recorded = events
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    assert_eq!(
        recorded,
        vec![
            "FetchingProfile",
            "DownloadingLibraries",
            "WritingVersionMetadata",
            "Completed",
        ]
    );

    assert_eq!(report.version_id, "fabric-loader-0.16.10-1.21.4");
    assert_eq!(report.total_libraries, 2);
    assert_eq!(report.downloaded_libraries, 2);
    assert!(report.version_json_path.is_file());
    assert!(
        layout
            .shared_libraries_dir()
            .join("net/fabricmc/fabric-loader/0.16.10/fabric-loader-0.16.10.jar")
            .is_file()
    );
    assert!(
        layout
            .shared_libraries_dir()
            .join("org/ow2/asm/asm/9.7.1/asm-9.7.1.jar")
            .is_file()
    );

    let updated = manager.get(&inst.manifest.id)?;
    assert_eq!(updated.manifest.loader.kind, LoaderKind::Fabric);
    assert_eq!(updated.manifest.loader.version.as_deref(), Some("0.16.10"));
    assert_eq!(
        updated.manifest.loader.version_id.as_deref(),
        Some("fabric-loader-0.16.10-1.21.4")
    );

    // 端到端衔接继承链拍平与启动命令组装。
    let merged = resolve_version_metadata(
        &layout.shared_versions_dir(),
        updated.manifest.launch_version_id(),
    )?;
    let launch_opts = LaunchOptions::for_instance(
        &layout,
        &updated,
        merged,
        JavaInstallation {
            executable: PathBuf::from("java"),
            raw_version: "21.0.5".to_owned(),
            major_version: 21,
            vendor: None,
            arch: JavaArch::X64,
        },
        LaunchAuthContext {
            account: AccountSummary {
                record_id: Uuid::nil(),
                username: "Steve".to_owned(),
                profile_uuid: Uuid::nil(),
                kind: AccountKind::Offline,
                skin_url: None,
                token_expires_at: None,
                offline_skin_id: None,
                offline_skin_variant: None,
            },
            access_token: None,
            authlib_injector: None,
        },
        rule_ctx,
    )?
    .with_launcher_version("0.2.0");
    let cmd = build_launch_command(&launch_opts)?;
    assert!(
        cmd.raw_args()
            .iter()
            .any(|a| a == "net.fabricmc.loader.impl.launch.knot.KnotClient")
    );
    assert!(cmd.raw_args().iter().any(|a| a.contains("asm-9.7.1.jar")));

    // 预取消令牌与非法版本 ID 校验。
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let cancel_err = installer
        .install("1.21.4", "0.16.10", &opts, cancelled, None)
        .await;
    assert!(matches!(cancel_err, Err(CoreError::Cancelled)));

    let bad_err = installer
        .install("../evil", "0.16.10", &opts, CancellationToken::new(), None)
        .await;
    assert!(matches!(bad_err, Err(CoreError::InvalidMetadata { .. })));

    let reserved_err = installer
        .install("CON", "0.16.10", &opts, CancellationToken::new(), None)
        .await;
    assert!(matches!(
        reserved_err,
        Err(CoreError::InvalidMetadata { .. })
    ));
    Ok(())
}

#[tokio::test]
async fn install_fabric_does_not_write_metadata_when_library_download_fails() -> Result<()> {
    let temp = new_temp_dir("fabric-fail")?;
    let layout = StorageLayout::new(&temp.0);
    let server = MockServer::start().await;
    let base = server.uri();

    let profile_json = format!(
        r#"{{
            "id": "fabric-loader-0.16.10-1.21.4",
            "inheritsFrom": "1.21.4",
            "type": "release",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "libraries": [
                {{ "name": "net.fabricmc:fabric-loader:0.16.10", "url": "{base}/maven/" }}
            ]
        }}"#
    );
    Mock::given(method("GET"))
        .and(path("/v2/versions/loader/1.21.4/0.16.10/profile/json"))
        .respond_with(ResponseTemplate::new(200).set_body_string(profile_json))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/maven/net/fabricmc/fabric-loader/0.16.10/fabric-loader-0.16.10.jar",
        ))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let dl_cfg = DownloaderConfig {
        max_retries: 0,
        ..DownloaderConfig::default()
    };
    let installer = FabricInstaller::new(client, Arc::new(DirectMockMirror), dl_cfg)?;
    let opts = FabricInstallOptions::for_storage(
        &layout,
        RuleContext::for_platform(OsName::Windows, OsArch::X64),
    )
    .with_meta_base_url(&base);

    let err = installer
        .install("1.21.4", "0.16.10", &opts, CancellationToken::new(), None)
        .await;
    assert!(err.is_err());

    let metadata_path = layout
        .shared_versions_dir()
        .join("fabric-loader-0.16.10-1.21.4")
        .join("fabric-loader-0.16.10-1.21.4.json");
    assert!(!metadata_path.exists());
    Ok(())
}
