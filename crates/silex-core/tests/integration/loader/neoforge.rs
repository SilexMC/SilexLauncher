//! NeoForge 版本列表查询与迷你安装器端到端测试。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use silex_core::config::{ProxyConfig, StorageLayout};
use silex_core::error::{CoreError, Result};
use silex_core::instance::{CreateInstanceRequest, InstanceManager, LoaderKind};
use silex_core::launch::build_launch_command;
use silex_core::loader::{
    InstanceBinding, NeoForgeInstallEvent, NeoForgeInstallOptions, NeoForgeInstaller,
    filter_neoforge_versions, neoforge_version_prefix,
};
use silex_core::minecraft::{OsArch, OsName, RuleContext, resolve_version_metadata};
use silex_core::net::{DownloaderConfig, HashAlgorithm, build_http_client_for_proxy, hash_bytes};
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::common::{
    DirectMirror, build_zip_bytes, create_fake_out_java, dummy_launch_options, new_temp_dir,
    seed_parent_version,
};

fn assert_neoforge_version_prefixes() {
    assert_eq!(neoforge_version_prefix("1.21").as_deref(), Some("21.0."));
    assert_eq!(neoforge_version_prefix("1.21.4").as_deref(), Some("21.4."));
    assert_eq!(neoforge_version_prefix("26.4").as_deref(), Some("26.4.0."));
    assert_eq!(
        neoforge_version_prefix("26.4.1").as_deref(),
        Some("26.4.1.")
    );
    assert_eq!(neoforge_version_prefix("1.21.4-rc1"), None);
    assert_eq!(neoforge_version_prefix("1.21.abc"), None);
    assert_eq!(neoforge_version_prefix("1.21."), None);
    assert_eq!(neoforge_version_prefix("1.21.4.1"), None);
    assert_eq!(neoforge_version_prefix("26"), None);
    assert_eq!(neoforge_version_prefix("26.4."), None);
    assert_eq!(neoforge_version_prefix("26.4-snapshot-1"), None);
    assert_eq!(neoforge_version_prefix("26.4.1.2"), None);
    assert_eq!(neoforge_version_prefix("2.0"), None);
}

#[test]
fn filters_modern_and_legacy_neoforge_versions() {
    assert_neoforge_version_prefixes();

    let year_raw = vec![
        "26.3.0.12-beta".to_owned(),
        "26.4.0.33-beta".to_owned(),
        "26.4.0.34-beta".to_owned(),
        "26.4.1.5-beta".to_owned(),
    ];
    let year_26_4 =
        filter_neoforge_versions("26.4", &year_raw, "https://maven.neoforged.net/releases");
    assert_eq!(year_26_4.len(), 2);
    assert_eq!(year_26_4[0].version, "26.4.0.34-beta");
    assert_eq!(year_26_4[1].version, "26.4.0.33-beta");
    assert!(year_26_4[0].is_beta);
    assert!(!year_26_4[0].is_legacy_forge);

    let year_26_4_1 =
        filter_neoforge_versions("26.4.1", &year_raw, "https://maven.neoforged.net/releases");
    assert_eq!(year_26_4_1.len(), 1);
    assert_eq!(year_26_4_1[0].version, "26.4.1.5-beta");

    let modern_raw = vec![
        "21.0.10-beta".to_owned(),
        "21.1.80".to_owned(),
        "21.1.90".to_owned(),
        "21.4.1".to_owned(),
    ];
    let modern = filter_neoforge_versions(
        "1.21.1",
        &modern_raw,
        "https://maven.neoforged.net/releases",
    );
    assert_eq!(modern.len(), 2);
    assert_eq!(modern[0].version, "21.1.90");
    assert_eq!(modern[1].version, "21.1.80");
    assert!(!modern[0].is_legacy_forge);

    let legacy_raw = vec![
        "1.20.1-47.1.82".to_owned(),
        "1.20.1-47.1.99".to_owned(),
        "1.20.1-47.1.106".to_owned(),
    ];
    let legacy = filter_neoforge_versions(
        "1.20.1",
        &legacy_raw,
        "https://maven.neoforged.net/releases",
    );
    assert_eq!(legacy.len(), 2);
    assert_eq!(legacy[0].version, "47.1.106");
    assert_eq!(legacy[0].raw_version, "1.20.1-47.1.106");
    assert!(legacy[0].is_legacy_forge);
}

#[tokio::test]
async fn rejects_broken_legacy_version_and_control_chars() -> Result<()> {
    let temp = new_temp_dir("neoforge", "reject")?;
    let layout = StorageLayout::new(&temp.0);
    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let installer =
        NeoForgeInstaller::new(client, Arc::new(DirectMirror), DownloaderConfig::default())?;
    let opts = NeoForgeInstallOptions::for_storage(
        &layout,
        "unused-java",
        RuleContext::for_platform(OsName::Windows, OsArch::X64),
    );

    let broken = installer
        .install("1.20.1", "47.1.82", &opts, CancellationToken::new(), None)
        .await;
    assert!(matches!(broken, Err(CoreError::InvalidConfig { .. })));

    let ctrl = installer
        .install("1.20.1\n", "47.1.99", &opts, CancellationToken::new(), None)
        .await;
    assert!(matches!(ctrl, Err(CoreError::InvalidMetadata { .. })));
    Ok(())
}

#[tokio::test]
async fn list_and_install_neoforge_end_to_end() -> Result<()> {
    let temp = new_temp_dir("neoforge", "e2e")?;
    let layout = StorageLayout::new(&temp.0);
    let server = MockServer::start().await;
    let base = server.uri();

    seed_parent_version(
        &layout,
        "1.21.1",
        r#"{
            "id": "1.21.1",
            "type": "release",
            "mainClass": "net.minecraft.client.main.Main",
            "assets": "17",
            "javaVersion": { "majorVersion": 21 },
            "arguments": {
                "game": ["--username", "${auth_player_name}", "--version", "${version_name}"],
                "jvm": ["-Djava.library.path=${natives_directory}", "-cp", "${classpath}"]
            },
            "libraries": []
        }"#,
    )?;

    let fake_java = create_fake_out_java(&temp.0)?;
    let tool_jar_bytes = build_zip_bytes(&[(
        "META-INF/MANIFEST.MF",
        b"Main-Class: net.neoforged.tool.Main\r\n",
    )])?;
    let out_payload = "neoforge-patched";
    let out_sha1 = hash_bytes(HashAlgorithm::Sha1, out_payload.as_bytes());

    let install_profile = format!(
        r#"{{
            "spec": 1,
            "profile": "neoforge",
            "version": "neoforge-21.1.90",
            "minecraft": "1.21.1",
            "json": "/version.json",
            "data": {{ "OUT_SHA": {{ "client": "'{out_sha1}'" }} }},
            "libraries": [
                {{ "name": "net.neoforged.tool:installer:1.0", "url": "{base}/releases/" }}
            ],
            "processors": [
                {{
                    "sides": ["client"],
                    "jar": "net.neoforged.tool:installer:1.0",
                    "args": ["--out", "[net.neoforged:patched:1.0]", "{out_payload}"],
                    "outputs": {{ "[net.neoforged:patched:1.0]": "{{OUT_SHA}}" }}
                }}
            ]
        }}"#
    );
    let version_json = format!(
        r#"{{
            "id": "neoforge-21.1.90",
            "inheritsFrom": "1.21.1",
            "type": "release",
            "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
            "arguments": {{
                "game": ["--fml.neoForgeVersion", "21.1.90"],
                "jvm": []
            }},
            "libraries": [
                {{ "name": "net.neoforged.fancymodloader:loader:4.0.34", "url": "{base}/releases/" }}
            ]
        }}"#
    );
    let installer_bytes = build_zip_bytes(&[
        ("install_profile.json", install_profile.as_bytes()),
        ("version.json", version_json.as_bytes()),
        (
            "maven/net/neoforged/tool/installer/1.0/installer-1.0.jar",
            &tool_jar_bytes,
        ),
    ])?;

    Mock::given(method("GET"))
        .and(path("/api/maven/versions/releases/net/neoforged/neoforge"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(r#"{"versions":["21.1.80","21.1.90","21.4.0"]}"#),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/releases/net/neoforged/neoforge/21.1.90/neoforge-21.1.90-installer.jar",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(installer_bytes))
        .mount(&server)
        .await;
    // 内嵌 maven/ 已本地解压，故意不挂载 tool/installer/1.0 路由以防回归重复下载。
    Mock::given(method("GET"))
        .and(path(
            "/releases/net/neoforged/fancymodloader/loader/4.0.34/loader-4.0.34.jar",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"fml-loader".to_vec()))
        .mount(&server)
        .await;

    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let installer =
        NeoForgeInstaller::new(client, Arc::new(DirectMirror), DownloaderConfig::default())?;

    let list = installer
        .list_versions(
            "1.21.1",
            Some(&format!("{base}/api/maven/versions/releases")),
            Some(&format!("{base}/releases")),
            CancellationToken::new(),
        )
        .await?;
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].version, "21.1.90");

    let manager = InstanceManager::new(layout.clone());
    let inst = manager.create(CreateInstanceRequest::new("NeoForge 实例", "1.21.1"))?;
    let rule_ctx = RuleContext::for_platform(OsName::Windows, OsArch::X64);
    let opts = NeoForgeInstallOptions::for_storage(&layout, fake_java, rule_ctx.clone())
        .with_maven_base_url(format!("{base}/releases"))
        .with_instance_binding(InstanceBinding::new(layout.clone(), &inst.manifest.id));

    let saw_writing = Arc::new(AtomicBool::new(false));
    let saw_cb = Arc::clone(&saw_writing);
    let progress = Arc::new(move |ev: NeoForgeInstallEvent| {
        if matches!(ev, NeoForgeInstallEvent::WritingVersionMetadata { .. }) {
            saw_cb.store(true, Ordering::SeqCst);
        }
    });

    let report = installer
        .install(
            "1.21.1",
            "21.1.90",
            &opts,
            CancellationToken::new(),
            Some(progress),
        )
        .await?;
    assert!(saw_writing.load(Ordering::SeqCst));
    assert_eq!(report.version_id, "neoforge-21.1.90");
    assert_eq!(report.extracted_maven_files, 1);
    assert_eq!(report.total_libraries, 1);
    assert_eq!(report.processor_report.executed_steps, 1);
    assert!(
        layout
            .shared_libraries_dir()
            .join("net/neoforged/patched/1.0/patched-1.0.jar")
            .is_file()
    );

    let updated = manager.get(&inst.manifest.id)?;
    assert_eq!(updated.manifest.loader.kind, LoaderKind::NeoForge);
    assert_eq!(updated.manifest.loader.version.as_deref(), Some("21.1.90"));

    let merged = resolve_version_metadata(
        &layout.shared_versions_dir(),
        updated.manifest.launch_version_id(),
    )?;
    let cmd = build_launch_command(&dummy_launch_options(
        &layout, &updated, merged, 21, "21.0.5", rule_ctx,
    )?)?;
    assert!(
        cmd.raw_args()
            .iter()
            .any(|a| a == "cpw.mods.bootstraplauncher.BootstrapLauncher")
    );
    assert!(cmd.raw_args().iter().any(|a| a == "--fml.neoForgeVersion"));
    Ok(())
}
