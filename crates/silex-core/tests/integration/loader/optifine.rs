//! OptiFine 版本列表解析、独立安装（含内嵌与远程 LaunchWrapper）及 Forge 共存模式测试。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use silex_core::config::{ProxyConfig, StorageLayout};
use silex_core::error::{CoreError, Result};
use silex_core::instance::{CreateInstanceRequest, InstanceManager, LoaderKind, LoaderSpec};
use silex_core::launch::build_launch_command;
use silex_core::loader::{
    InstanceBinding, LAUNCHWRAPPER_LEGACY_COORD, OptiFineInstallMode, OptiFineInstallOptions,
    OptiFineInstaller, OptiFineTarget, parse_optifine_version_list, split_optifine_version,
};
use silex_core::minecraft::{OsArch, OsName, RuleContext, resolve_version_metadata};
use silex_core::net::{DownloaderConfig, build_http_client_for_proxy};
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::common::{
    DirectMirror, build_zip_bytes, dummy_launch_options, new_temp_dir, seed_parent_version,
};

fn create_fake_patcher_java(dir: &Path) -> Result<PathBuf> {
    #[cfg(windows)]
    {
        let script = dir.join("fake_patcher.cmd");
        let body = "@echo off\r\n\
setlocal\r\n\
if not exist \"%~dp6\" mkdir \"%~dp6\"\r\n\
>\"%~6\" set /p=\"patched-optifine-jar\"<nul\r\n\
exit /b 0\r\n";
        fs::write(&script, body).map_err(|source| CoreError::Io {
            path: script.clone(),
            source,
        })?;
        Ok(script)
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let script = dir.join("fake_patcher.sh");
        let body = "#!/bin/sh\nmkdir -p \"$(dirname \"$6\")\"\nprintf \"patched-optifine-jar\" > \"$6\"\nexit 0\n";
        fs::write(&script, body).map_err(|source| CoreError::Io {
            path: script.clone(),
            source,
        })?;
        let mut perms = fs::metadata(&script)
            .map_err(|source| CoreError::Io {
                path: script.clone(),
                source,
            })?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&script, perms).map_err(|source| CoreError::Io {
            path: script.clone(),
            source,
        })?;
        Ok(script)
    }
}

#[test]
fn parses_optifine_versions_and_splits_identifier() -> Result<()> {
    let body = r#"[
        {"type": "HD_U", "patch": "I5", "filename": "OptiFine_1.20.1_HD_U_I5.jar", "forge": "Forge 47.1.0"},
        {"type": "HD_U", "patch": "I7", "filename": "OptiFine_1.20.1_HD_U_I7.jar"}
    ]"#;
    let parsed = parse_optifine_version_list("1.20.1", body, "https://bmclapi2.bangbang93.com")?;
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].display_version(), "HD_U_I7");
    assert_eq!(
        parsed[0].download_url,
        "https://bmclapi2.bangbang93.com/optifine/1.20.1/HD_U/I7"
    );
    assert_eq!(parsed[1].forge.as_deref(), Some("Forge 47.1.0"));
    assert_eq!(
        split_optifine_version("HD_U_I7")?,
        ("HD_U".to_owned(), "I7".to_owned())
    );
    assert_eq!(
        split_optifine_version("HD_U_I7_pre1")?,
        ("HD_U".to_owned(), "I7_pre1".to_owned())
    );
    assert_eq!(
        split_optifine_version("HD_U_I10_pre12")?,
        ("HD_U".to_owned(), "I10_pre12".to_owned())
    );
    assert_eq!(
        split_optifine_version("HD_D5")?,
        ("HD".to_owned(), "D5".to_owned())
    );
    assert_eq!(
        split_optifine_version("HD_D5_pre2")?,
        ("HD".to_owned(), "D5_pre2".to_owned())
    );
    for invalid in ["invalid", "_I7", "HD_", "HD__I7"] {
        assert!(split_optifine_version(invalid).is_err());
    }

    let unsorted = r#"[
        {"type": "HD_U", "patch": "I7_pre1"},
        {"type": "HD_U", "patch": "I7_pre10"},
        {"type": "HD_U", "patch": "I7"},
        {"type": "HD_U", "patch": "I9"},
        {"type": "HD_U", "patch": "I10"},
        {"type": "HD_U", "patch": "I7_pre2"},
        {"type": "HD_U", "patch": "J1_pre1"}
    ]"#;
    let sorted =
        parse_optifine_version_list("1.20.4", unsorted, "https://bmclapi2.bangbang93.com")?;
    let patches: Vec<&str> = sorted.iter().map(|e| e.patch.as_str()).collect();
    assert_eq!(
        patches,
        vec![
            "J1_pre1", "I10", "I9", "I7", "I7_pre10", "I7_pre2", "I7_pre1"
        ]
    );
    Ok(())
}

#[tokio::test]
async fn install_optifine_standalone_with_embedded_launchwrapper() -> Result<()> {
    let temp = new_temp_dir("optifine", "standalone-of")?;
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

    let fake_java = create_fake_patcher_java(&temp.0)?;
    let installer_bytes = build_zip_bytes(&[
        ("launchwrapper-of.txt", b"2.3\n"),
        ("launchwrapper-of-2.3.jar", b"lw-of-2.3-jar"),
    ])?;
    Mock::given(method("GET"))
        .and(path("/optifine/1.20.1/HD_U/I7"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(installer_bytes))
        .mount(&server)
        .await;

    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let installer =
        OptiFineInstaller::new(client, Arc::new(DirectMirror), DownloaderConfig::default())?;
    let manager = InstanceManager::new(layout.clone());
    let inst = manager.create(CreateInstanceRequest::new("OptiFine 独立", "1.20.1"))?;
    let rule_ctx = RuleContext::for_platform(OsName::Windows, OsArch::X64);
    let opts = OptiFineInstallOptions::for_storage(
        &layout,
        OptiFineInstallMode::Standalone {
            java_executable: fake_java,
        },
    )
    .with_api_base_url(&base)
    .with_instance_binding(InstanceBinding::new(layout.clone(), &inst.manifest.id));

    let report = installer
        .install(
            OptiFineTarget {
                mc_version: "1.20.1",
                optifine_type: "HD_U",
                patch: "I7",
            },
            &opts,
            CancellationToken::new(),
            None,
        )
        .await?;
    assert_eq!(
        report.launchwrapper_coord.as_deref(),
        Some("optifine:launchwrapper-of:2.3")
    );
    assert!(
        layout
            .shared_libraries_dir()
            .join("optifine/launchwrapper-of/2.3/launchwrapper-of-2.3.jar")
            .is_file()
    );
    assert!(
        report
            .patched_library_path
            .as_ref()
            .is_some_and(|p| p.is_file())
    );

    let updated = manager.get(&inst.manifest.id)?;
    assert_eq!(updated.manifest.loader.kind, LoaderKind::OptiFine);
    let merged = resolve_version_metadata(
        &layout.shared_versions_dir(),
        updated.manifest.launch_version_id(),
    )?;
    let cmd = build_launch_command(&dummy_launch_options(
        &layout, &updated, merged, 17, "17.0.10", rule_ctx,
    )?)?;
    assert!(cmd.raw_args().iter().any(|a| a == "--tweakClass"));
    assert!(
        cmd.raw_args()
            .iter()
            .any(|a| a == "optifine.OptiFineTweaker")
    );
    Ok(())
}

#[tokio::test]
async fn install_optifine_standalone_downloads_legacy_launchwrapper() -> Result<()> {
    let temp = new_temp_dir("optifine", "standalone-legacy")?;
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
            "minecraftArguments": "--username ${auth_player_name} --version ${version_name}",
            "libraries": []
        }"#,
    )?;

    let fake_java = create_fake_patcher_java(&temp.0)?;
    let installer_bytes = build_zip_bytes(&[("README.txt", b"no launchwrapper-of")])?;
    Mock::given(method("GET"))
        .and(path("/optifine/1.12.2/HD_U/G5"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(installer_bytes))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/net/minecraft/launchwrapper/1.12/launchwrapper-1.12.jar",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"lw-1.12".to_vec()))
        .mount(&server)
        .await;

    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let installer =
        OptiFineInstaller::new(client, Arc::new(DirectMirror), DownloaderConfig::default())?;
    let opts = OptiFineInstallOptions::for_storage(
        &layout,
        OptiFineInstallMode::Standalone {
            java_executable: fake_java,
        },
    )
    .with_api_base_url(&base)
    .with_libraries_base_url(&base);

    let report = installer
        .install(
            OptiFineTarget {
                mc_version: "1.12.2",
                optifine_type: "HD_U",
                patch: "G5",
            },
            &opts,
            CancellationToken::new(),
            None,
        )
        .await?;
    assert_eq!(
        report.launchwrapper_coord.as_deref(),
        Some(LAUNCHWRAPPER_LEGACY_COORD)
    );
    assert!(
        layout
            .shared_libraries_dir()
            .join("net/minecraft/launchwrapper/1.12/launchwrapper-1.12.jar")
            .is_file()
    );
    Ok(())
}

#[tokio::test]
async fn install_optifine_forge_mod_preserves_forge_binding() -> Result<()> {
    let temp = new_temp_dir("optifine", "forge-mod")?;
    let layout = StorageLayout::new(&temp.0);
    let server = MockServer::start().await;
    let base = server.uri();

    let manager = InstanceManager::new(layout.clone());
    let inst = manager.create(CreateInstanceRequest::new("Forge+OptiFine", "1.20.1"))?;
    manager.update_loader(
        &inst.manifest.id,
        LoaderSpec::new(LoaderKind::Forge, "47.3.0").with_version_id("1.20.1-forge-47.3.0"),
    )?;
    Mock::given(method("GET"))
        .and(path("/optifine/1.20.1/HD_U/I7"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"optifine-mod-jar".to_vec()))
        .mount(&server)
        .await;

    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let installer =
        OptiFineInstaller::new(client, Arc::new(DirectMirror), DownloaderConfig::default())?;
    let opts = OptiFineInstallOptions::for_storage(
        &layout,
        OptiFineInstallMode::ForgeMod {
            mods_dir: inst.mods_dir(),
        },
    )
    .with_api_base_url(&base);

    let report = installer
        .install(
            OptiFineTarget {
                mc_version: "1.20.1",
                optifine_type: "HD_U",
                patch: "I7",
            },
            &opts,
            CancellationToken::new(),
            None,
        )
        .await?;
    assert!(report.version_id.is_none());
    let expected_mod = inst.mods_dir().join("OptiFine_1.20.1_HD_U_I7.jar");
    assert_eq!(report.mod_jar_path.as_deref(), Some(expected_mod.as_path()));
    assert!(expected_mod.is_file());

    let refreshed = manager.get(&inst.manifest.id)?;
    assert_eq!(refreshed.manifest.loader.kind, LoaderKind::Forge);
    assert_eq!(refreshed.manifest.loader.version.as_deref(), Some("47.3.0"));
    Ok(())
}
