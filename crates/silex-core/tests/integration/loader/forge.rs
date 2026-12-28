//! Forge 版本列表解析、现代 1.20.1 与经典 1.12.2 端到端安装测试。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use silex_core::config::{ProxyConfig, StorageLayout};
use silex_core::error::{CoreError, Result};
use silex_core::instance::{CreateInstanceRequest, InstanceManager, LoaderKind};
use silex_core::launch::build_launch_command;
use silex_core::loader::{
    ForgeInstallEvent, ForgeInstallMode, ForgeInstallOptions, ForgeInstaller, InstanceBinding,
    build_forge_installer_url, parse_forge_version_list,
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

#[test]
fn parses_bmclapi_and_official_forge_version_lists() -> Result<()> {
    let bmcl_body = r#"[
        {"build": 200, "version": "47.2.0", "modified": "2023-10-01"},
        {"build": 250, "version": "47.3.0", "branch": null, "modified": "2024-06-01"},
        {"build": 210, "version": "47.2.1", "branch": "1.20.1"}
    ]"#;
    let bmcl = parse_forge_version_list("1.20.1", bmcl_body, "https://maven.minecraftforge.net")?;
    assert_eq!(bmcl.len(), 3);
    assert_eq!(bmcl[0].version, "47.3.0");
    assert_eq!(bmcl[0].build, Some(250));
    assert_eq!(bmcl[1].branch.as_deref(), Some("1.20.1"));
    assert!(bmcl[1].raw_version.ends_with("1.20.1-47.2.1-1.20.1"));

    let official_body = r#"{
        "1.8.9": ["1.8.9-11.15.1.1722", "1.8.9-11.15.1.2318-1.8.9"],
        "1.20.1": ["1.20.1-47.2.0", "1.20.1-47.3.0"]
    }"#;
    let official =
        parse_forge_version_list("1.8.9", official_body, "https://maven.minecraftforge.net")?;
    assert_eq!(official.len(), 2);
    assert_eq!(official[0].version, "11.15.1.2318");
    assert_eq!(official[0].branch.as_deref(), Some("1.8.9"));
    assert_eq!(
        build_forge_installer_url(
            "1.8.9",
            "11.15.1.2318",
            Some("1.8.9"),
            "https://maven.minecraftforge.net/"
        ),
        "https://maven.minecraftforge.net/net/minecraftforge/forge/1.8.9-11.15.1.2318-1.8.9/forge-1.8.9-11.15.1.2318-1.8.9-installer.jar"
    );
    Ok(())
}

#[tokio::test]
async fn install_modern_forge_1_20_1_end_to_end() -> Result<()> {
    let temp = new_temp_dir("forge", "modern")?;
    let layout = StorageLayout::new(&temp.0);
    let server = MockServer::start().await;
    let base = server.uri();

    seed_parent_version(
        &layout,
        "1.20.1",
        r#"{
            "id": "1.20.1",
            "type": "release",
            "mainClass": "net.minecraft.client.main.Main",
            "assets": "5",
            "javaVersion": { "majorVersion": 17 },
            "arguments": {
                "game": ["--username", "${auth_player_name}", "--version", "${version_name}"],
                "jvm": ["-Djava.library.path=${natives_directory}", "-cp", "${classpath}"]
            },
            "libraries": []
        }"#,
    )?;

    let fake_java = create_fake_out_java(&temp.0)?;
    let tool_jar = build_zip_bytes(&[(
        "META-INF/MANIFEST.MF",
        b"Main-Class: net.minecraftforge.tool.Main\r\n",
    )])?;
    let out_payload = "forge-modern-patched";
    let out_sha1 = hash_bytes(HashAlgorithm::Sha1, out_payload.as_bytes());
    let install_profile = format!(
        r#"{{
            "spec": 1,
            "profile": "forge",
            "version": "1.20.1-forge-47.3.0",
            "minecraft": "1.20.1",
            "json": "/version.json",
            "data": {{ "OUT_SHA": {{ "client": "'{out_sha1}'" }} }},
            "libraries": [{{ "name": "net.minecraftforge:tool:1.0", "url": "{base}/" }}],
            "processors": [{{
                "sides": ["client"],
                "jar": "net.minecraftforge:tool:1.0",
                "args": ["--out", "[net.minecraftforge:patched:1.0]", "{out_payload}"],
                "outputs": {{ "[net.minecraftforge:patched:1.0]": "{{OUT_SHA}}" }}
            }}]
        }}"#
    );
    let version_json = format!(
        r#"{{
            "id": "1.20.1-forge-47.3.0",
            "inheritsFrom": "1.20.1",
            "type": "release",
            "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
            "arguments": {{
                "game": ["--launchTarget", "forgeclient", "--fml.forgeVersion", "47.3.0"],
                "jvm": []
            }},
            "libraries": [{{ "name": "net.minecraftforge:fmlloader:1.20.1-47.3.0", "url": "{base}/" }}]
        }}"#
    );
    let installer_bytes = build_zip_bytes(&[
        ("install_profile.json", install_profile.as_bytes()),
        ("version.json", version_json.as_bytes()),
        ("maven/net/minecraftforge/tool/1.0/tool-1.0.jar", &tool_jar),
    ])?;

    Mock::given(method("GET"))
        .and(path(
            "/net/minecraftforge/forge/1.20.1-47.3.0/forge-1.20.1-47.3.0-installer.jar",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(installer_bytes))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/net/minecraftforge/fmlloader/1.20.1-47.3.0/fmlloader-1.20.1-47.3.0.jar",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"fml-jar".to_vec()))
        .mount(&server)
        .await;

    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let installer =
        ForgeInstaller::new(client, Arc::new(DirectMirror), DownloaderConfig::default())?;
    let manager = InstanceManager::new(layout.clone());
    let inst = manager.create(CreateInstanceRequest::new("Forge 1.20.1", "1.20.1"))?;
    let rule_ctx = RuleContext::for_platform(OsName::Windows, OsArch::X64);
    let opts = ForgeInstallOptions::for_storage(&layout, fake_java, rule_ctx.clone())
        .with_maven_base_url(&base)
        .with_instance_binding(InstanceBinding::new(layout.clone(), &inst.manifest.id));

    let saw_writing = Arc::new(AtomicBool::new(false));
    let saw_cb = Arc::clone(&saw_writing);
    let progress = Arc::new(move |ev: ForgeInstallEvent| {
        if matches!(ev, ForgeInstallEvent::WritingVersionMetadata { .. }) {
            saw_cb.store(true, Ordering::SeqCst);
        }
    });

    let report = installer
        .install(
            "1.20.1",
            "47.3.0",
            &opts,
            CancellationToken::new(),
            Some(progress),
        )
        .await?;
    assert!(saw_writing.load(Ordering::SeqCst));
    assert_eq!(report.mode, ForgeInstallMode::Modern);
    assert_eq!(report.extracted_files, 1);
    assert_eq!(report.total_libraries, 1);
    assert_eq!(report.processor_report.executed_steps, 1);

    let updated = manager.get(&inst.manifest.id)?;
    assert_eq!(updated.manifest.loader.kind, LoaderKind::Forge);
    let merged = resolve_version_metadata(
        &layout.shared_versions_dir(),
        updated.manifest.launch_version_id(),
    )?;
    let cmd = build_launch_command(&dummy_launch_options(
        &layout, &updated, merged, 17, "17.0.10", rule_ctx,
    )?)?;
    assert!(cmd.raw_args().iter().any(|a| a == "--fml.forgeVersion"));
    Ok(())
}

#[tokio::test]
async fn install_legacy_forge_1_12_2_end_to_end() -> Result<()> {
    let temp = new_temp_dir("forge", "legacy")?;
    let layout = StorageLayout::new(&temp.0);
    let server = MockServer::start().await;
    let base = server.uri();

    seed_parent_version(
        &layout,
        "1.12.2",
        r#"{
            "id": "1.12.2",
            "type": "release",
            "mainClass": "net.minecraft.client.main.Main",
            "assets": "1.12",
            "minecraftArguments": "--username ${auth_player_name} --version ${version_name}",
            "libraries": []
        }"#,
    )?;

    let legacy_profile = format!(
        r#"{{
            "install": {{
                "profileName": "forge",
                "target": "1.12.2-forge-14.23.5.2860",
                "path": "net.minecraftforge:forge:1.12.2-14.23.5.2860",
                "version": "forge 14.23.5.2860",
                "filePath": "forge-1.12.2-14.23.5.2860-universal.jar",
                "minecraft": "1.12.2"
            }},
            "versionInfo": {{
                "id": "1.12.2-forge-14.23.5.2860",
                "inheritsFrom": "1.12.2",
                "type": "release",
                "mainClass": "net.minecraft.launchwrapper.Launch",
                "minecraftArguments": "--username ${{auth_player_name}} --version ${{version_name}} --tweakClass net.minecraftforge.fml.common.launcher.FMLTweaker",
                "libraries": [
                    {{ "name": "net.minecraftforge:forge:1.12.2-14.23.5.2860", "url": "http://files.minecraftforge.net/maven/" }},
                    {{ "name": "org.ow2.asm:asm-all:5.2", "url": "{base}/", "clientreq": true }},
                    {{ "name": "org.scala-lang:server-only:2.11.1", "url": "{base}/", "clientreq": false }}
                ]
            }}
        }}"#
    );
    let installer_bytes = build_zip_bytes(&[
        ("install_profile.json", legacy_profile.as_bytes()),
        ("forge-1.12.2-14.23.5.2860-universal.jar", b"universal-jar"),
    ])?;

    Mock::given(method("GET"))
        .and(path(
            "/net/minecraftforge/forge/1.12.2-14.23.5.2860/forge-1.12.2-14.23.5.2860-installer.jar",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(installer_bytes))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/org/ow2/asm/asm-all/5.2/asm-all-5.2.jar"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"asm-jar".to_vec()))
        .mount(&server)
        .await;

    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let installer =
        ForgeInstaller::new(client, Arc::new(DirectMirror), DownloaderConfig::default())?;
    let manager = InstanceManager::new(layout.clone());
    let inst = manager.create(CreateInstanceRequest::new("Forge 1.12.2", "1.12.2"))?;
    let rule_ctx = RuleContext::for_platform(OsName::Windows, OsArch::X64);
    let opts = ForgeInstallOptions::for_storage(&layout, "unused-java", rule_ctx.clone())
        .with_maven_base_url(&base)
        .with_instance_binding(InstanceBinding::new(layout.clone(), &inst.manifest.id));

    let report = installer
        .install(
            "1.12.2",
            "14.23.5.2860",
            &opts,
            CancellationToken::new(),
            None,
        )
        .await?;
    assert_eq!(report.mode, ForgeInstallMode::Legacy);
    assert_eq!(report.total_libraries, 1);
    assert_eq!(report.processor_report.total_steps, 0);
    assert!(
        layout
            .shared_libraries_dir()
            .join("net/minecraftforge/forge/1.12.2-14.23.5.2860/forge-1.12.2-14.23.5.2860.jar")
            .is_file()
    );
    assert!(
        !layout
            .shared_libraries_dir()
            .join("org/scala-lang/server-only/2.11.1/server-only-2.11.1.jar")
            .exists()
    );

    let updated = manager.get(&inst.manifest.id)?;
    let merged = resolve_version_metadata(
        &layout.shared_versions_dir(),
        updated.manifest.launch_version_id(),
    )?;
    let cmd = build_launch_command(&dummy_launch_options(
        &layout,
        &updated,
        merged,
        8,
        "1.8.0_402",
        rule_ctx,
    )?)?;
    assert!(cmd.raw_args().iter().any(|a| a == "--tweakClass"));
    assert!(
        cmd.raw_args()
            .iter()
            .any(|a| a == "net.minecraftforge.fml.common.launcher.FMLTweaker")
    );
    Ok(())
}

#[tokio::test]
async fn legacy_forge_rejects_zip_slip_file_path() -> Result<()> {
    let temp = new_temp_dir("forge", "zipslip")?;
    let layout = StorageLayout::new(&temp.0);
    let server = MockServer::start().await;
    let base = server.uri();

    seed_parent_version(
        &layout,
        "1.12.2",
        r#"{"id":"1.12.2","mainClass":"net.minecraft.client.main.Main","libraries":[]}"#,
    )?;
    let bad_profile = r#"{
        "install": { "path": "net.minecraftforge:forge:1.12.2-14.23.5.2860", "filePath": "../evil.jar" },
        "versionInfo": {
            "id": "1.12.2-forge-14.23.5.2860",
            "inheritsFrom": "1.12.2",
            "mainClass": "net.minecraft.launchwrapper.Launch",
            "libraries": []
        }
    }"#;
    let installer_bytes = build_zip_bytes(&[("install_profile.json", bad_profile.as_bytes())])?;

    Mock::given(method("GET"))
        .and(path(
            "/net/minecraftforge/forge/1.12.2-14.23.5.2860/forge-1.12.2-14.23.5.2860-installer.jar",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(installer_bytes))
        .mount(&server)
        .await;

    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let installer =
        ForgeInstaller::new(client, Arc::new(DirectMirror), DownloaderConfig::default())?;
    let opts = ForgeInstallOptions::for_storage(
        &layout,
        "unused-java",
        RuleContext::for_platform(OsName::Windows, OsArch::X64),
    )
    .with_maven_base_url(&base);
    let err = installer
        .install(
            "1.12.2",
            "14.23.5.2860",
            &opts,
            CancellationToken::new(),
            None,
        )
        .await;
    assert!(matches!(err, Err(CoreError::InvalidMetadata { .. })));
    Ok(())
}
