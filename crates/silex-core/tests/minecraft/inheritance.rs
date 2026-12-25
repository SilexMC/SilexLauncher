//! `version.json` `inheritsFrom` 多层继承链合并引擎与启动参数打通测试。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use silex_core::auth::{AccountKind, AccountSummary};
use silex_core::error::{CoreError, Result};
use silex_core::instance::ResolvedInstanceSettings;
use silex_core::java::{JavaArch, JavaInstallation};
use silex_core::launch::{LaunchAuthContext, LaunchOptions, build_launch_command};
use silex_core::minecraft::{
    MAX_INHERITANCE_DEPTH, OsArch, OsName, RuleContext, VersionMetadata, merge_version_metadata,
    resolve_version_metadata, resolve_version_with_loader,
};
use uuid::Uuid;

const PARENT_1_21_4: &str = r#"{
    "id": "1.21.4",
    "type": "release",
    "mainClass": "net.minecraft.client.main.Main",
    "assets": "19",
    "assetIndex": {
        "id": "19",
        "sha1": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "size": 1000,
        "url": "https://piston-meta.mojang.com/v1/packages/aaa/19.json"
    },
    "downloads": {
        "client": {
            "sha1": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "size": 2000,
            "url": "https://piston-data.mojang.com/v1/objects/bbb/client.jar"
        }
    },
    "javaVersion": {
        "component": "java-runtime-delta",
        "majorVersion": 21
    },
    "arguments": {
        "game": ["--username", "${auth_player_name}", "--version", "${version_name}"],
        "jvm": ["-Djava.library.path=${natives_directory}", "-cp", "${classpath}"]
    },
    "libraries": [
        { "name": "org.ow2.asm:asm:9.6" },
        {
            "name": "org.lwjgl:lwjgl:3.3.3:natives-windows",
            "rules": [{ "action": "allow", "os": { "name": "windows" } }]
        },
        {
            "name": "org.lwjgl:lwjgl:3.3.3:natives-linux",
            "rules": [{ "action": "allow", "os": { "name": "linux" } }]
        },
        { "name": "com.mojang:brigadier:1.3.10" }
    ]
}"#;

const CHILD_FABRIC_1_21_4: &str = r#"{
    "id": "fabric-loader-0.16.10-1.21.4",
    "inheritsFrom": "1.21.4",
    "type": "release",
    "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
    "arguments": {
        "game": ["--fabric-extra"],
        "jvm": ["-DFabricMcEmu=net.minecraft.client.main.Main"]
    },
    "libraries": [
        { "name": "org.ow2.asm:asm:9.7.1", "url": "https://maven.fabricmc.net/" },
        {
            "name": "org.lwjgl:lwjgl:3.3.4:natives-windows",
            "rules": [{ "action": "allow", "os": { "name": "windows" } }]
        },
        { "name": "net.fabricmc:fabric-loader:0.16.10", "url": "https://maven.fabricmc.net/" }
    ]
}"#;

const CHILD_NEOFORGE_1_21_1: &str = r#"{
    "id": "neoforge-21.1.90",
    "inheritsFrom": "1.21.4",
    "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
    "arguments": {
        "game": ["--fml.neoForgeVersion", "21.1.90"],
        "jvm": ["-Djava.net.preferIPv6Addresses=system"]
    },
    "libraries": [
        { "name": "net.neoforged.fancymodloader:loader:4.0.34" }
    ]
}"#;

const PARENT_1_12_2: &str = r#"{
    "id": "1.12.2",
    "type": "release",
    "mainClass": "net.minecraft.client.main.Main",
    "minecraftArguments": "--username ${auth_player_name} --version ${version_name}",
    "assets": "1.12",
    "libraries": [
        { "name": "org.ow2.asm:asm:5.2" },
        { "name": "net.sf.jopt-simple:jopt-simple:5.0.3" }
    ]
}"#;

const CHILD_LEGACY_FORGE_1_12_2: &str = r#"{
    "id": "1.12.2-forge-14.23.5.2860",
    "inheritsFrom": "1.12.2",
    "mainClass": "net.minecraft.launchwrapper.Launch",
    "minecraftArguments": "--username ${auth_player_name} --version ${version_name} --tweakClass net.minecraftforge.fml.common.launcher.FMLTweaker",
    "libraries": [
        { "name": "org.ow2.asm:asm:6.2" },
        { "name": "net.minecraftforge:forge:1.12.2-14.23.5.2860" }
    ]
}"#;

fn temp_versions_dir(tag: &str) -> Result<PathBuf> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("silex-inherit-{tag}-{nanos}"));
    fs::create_dir_all(&dir).map_err(|source| CoreError::Io {
        path: dir.clone(),
        source,
    })?;
    Ok(dir)
}

fn write_version_json(versions_dir: &Path, id: &str, content: &str) -> Result<()> {
    let target = versions_dir.join(id).join(format!("{id}.json"));
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|source| CoreError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    fs::write(&target, content).map_err(|source| CoreError::Io {
        path: target,
        source,
    })
}

fn dummy_launch_options(version: VersionMetadata) -> LaunchOptions {
    LaunchOptions {
        mc_root: PathBuf::from("C:/mc-shared"),
        version,
        instance: ResolvedInstanceSettings {
            game_dir: PathBuf::from("C:/instances/test"),
            isolated: true,
            java_path: None,
            min_memory_mb: 512,
            max_memory_mb: 2048,
            window_width: 1280,
            window_height: 720,
            custom_jvm_args: Vec::new(),
        },
        java: JavaInstallation {
            executable: PathBuf::from("java"),
            raw_version: "21.0.5".to_owned(),
            major_version: 21,
            vendor: None,
            arch: JavaArch::X64,
        },
        auth: LaunchAuthContext {
            account: AccountSummary {
                record_id: Uuid::nil(),
                username: "Steve".to_owned(),
                profile_uuid: Uuid::nil(),
                kind: AccountKind::Offline,
                skin_url: None,
                token_expires_at: None,
            },
            access_token: None,
            authlib_injector: None,
        },
        natives_dir: PathBuf::from("C:/instances/test/natives"),
        rule_context: RuleContext::for_platform(OsName::Windows, OsArch::X64),
        launcher_name: "SilexLauncher".to_owned(),
        launcher_version: "0.2.0".to_owned(),
        quick_play_singleplayer: None,
    }
}

#[test]
fn merges_fabric_inheritance_and_builds_launch_command() -> Result<()> {
    let parent = VersionMetadata::from_json_str(PARENT_1_21_4)?;
    let child = VersionMetadata::from_json_str(CHILD_FABRIC_1_21_4)?;

    // 未拍平继承链直接调用启动命令应被拒绝。
    let err = build_launch_command(&dummy_launch_options(child.clone()));
    assert!(matches!(err, Err(CoreError::InvalidMetadata { .. })));

    let merged = merge_version_metadata(&parent, &child)?;
    assert_eq!(merged.id, "fabric-loader-0.16.10-1.21.4");
    assert_eq!(merged.inherits_from, None);
    assert_eq!(merged.effective_jar_id(), "1.21.4");
    assert_eq!(
        merged.main_class,
        "net.fabricmc.loader.impl.launch.knot.KnotClient"
    );
    assert_eq!(merged.assets.as_deref(), Some("19"));
    assert_eq!(merged.required_java_major_version(), 21);

    // 子库覆盖同键父库（asm 9.7.1 覆盖 9.6；windows natives 3.3.4 覆盖 3.3.3），同时保留 linux natives。
    let lib_names: Vec<&str> = merged.libraries.iter().map(|l| l.name.as_str()).collect();
    assert!(lib_names.contains(&"org.ow2.asm:asm:9.7.1"));
    assert!(!lib_names.contains(&"org.ow2.asm:asm:9.6"));
    assert!(lib_names.contains(&"org.lwjgl:lwjgl:3.3.4:natives-windows"));
    assert!(!lib_names.contains(&"org.lwjgl:lwjgl:3.3.3:natives-windows"));
    assert!(lib_names.contains(&"org.lwjgl:lwjgl:3.3.3:natives-linux"));
    assert!(lib_names.contains(&"net.fabricmc:fabric-loader:0.16.10"));
    assert!(lib_names.contains(&"com.mojang:brigadier:1.3.10"));

    // 校验启动参数：主类与子版本 ID 正确，Classpath 含新版 asm、不含旧版 asm，且引用父版本 1.21.4.jar。
    let cmd = build_launch_command(&dummy_launch_options(merged))?;
    let raw = cmd.raw_args();
    assert!(raw.iter().any(|a| a == "--fabric-extra"));
    assert!(
        raw.iter()
            .any(|a| a == "-DFabricMcEmu=net.minecraft.client.main.Main")
    );
    assert!(
        raw.iter()
            .any(|a| a == "net.fabricmc.loader.impl.launch.knot.KnotClient")
    );

    let cp_idx = raw.iter().position(|a| a == "-cp");
    assert!(cp_idx.is_some());
    if let Some(idx) = cp_idx {
        let cp = &raw[idx + 1];
        assert!(cp.contains("asm-9.7.1.jar"));
        assert!(!cp.contains("asm-9.6.jar"));
        assert!(cp.contains("1.21.4.jar"));
    }
    let ver_idx = raw.iter().position(|a| a == "--version");
    assert!(ver_idx.is_some());
    if let Some(idx) = ver_idx {
        assert_eq!(raw[idx + 1], "fabric-loader-0.16.10-1.21.4");
    }
    Ok(())
}

#[test]
fn merges_neoforge_and_legacy_forge_metadata() -> Result<()> {
    let parent_modern = VersionMetadata::from_json_str(PARENT_1_21_4)?;
    let child_neo = VersionMetadata::from_json_str(CHILD_NEOFORGE_1_21_1)?;
    let neo = merge_version_metadata(&parent_modern, &child_neo)?;
    assert_eq!(neo.effective_jar_id(), "1.21.4");
    assert!(
        neo.resolved_game_arguments(&RuleContext::for_platform(OsName::Windows, OsArch::X64))
            .contains(&"--fml.neoForgeVersion".to_owned())
    );

    let parent_legacy = VersionMetadata::from_json_str(PARENT_1_12_2)?;
    let child_legacy = VersionMetadata::from_json_str(CHILD_LEGACY_FORGE_1_12_2)?;
    let legacy = merge_version_metadata(&parent_legacy, &child_legacy)?;
    assert_eq!(legacy.main_class, "net.minecraft.launchwrapper.Launch");
    assert_eq!(legacy.effective_jar_id(), "1.12.2");
    assert!(legacy.arguments.is_none());
    let game_args =
        legacy.resolved_game_arguments(&RuleContext::for_platform(OsName::Windows, OsArch::X64));
    assert!(game_args.contains(&"--tweakClass".to_owned()));
    assert!(
        legacy
            .libraries
            .iter()
            .any(|l| l.name == "org.ow2.asm:asm:6.2")
    );
    assert!(
        !legacy
            .libraries
            .iter()
            .any(|l| l.name == "org.ow2.asm:asm:5.2")
    );
    Ok(())
}

#[test]
fn resolves_multi_layer_inheritance_chain_from_disk() -> Result<()> {
    let versions_dir = temp_versions_dir("multi")?;
    write_version_json(&versions_dir, "1.21.4", PARENT_1_21_4)?;
    write_version_json(
        &versions_dir,
        "fabric-loader-0.16.10-1.21.4",
        CHILD_FABRIC_1_21_4,
    )?;
    let optifine_layer = r#"{
        "id": "optifine-over-fabric",
        "inheritsFrom": "fabric-loader-0.16.10-1.21.4",
        "libraries": [
            { "name": "optifine:OptiFine:1.21.4_HD_U_J2" }
        ]
    }"#;
    write_version_json(&versions_dir, "optifine-over-fabric", optifine_layer)?;

    let merged = resolve_version_metadata(&versions_dir, "optifine-over-fabric")?;
    assert_eq!(merged.id, "optifine-over-fabric");
    assert_eq!(merged.inherits_from, None);
    assert_eq!(merged.effective_jar_id(), "1.21.4");
    assert_eq!(
        merged.main_class,
        "net.fabricmc.loader.impl.launch.knot.KnotClient"
    );
    assert!(
        merged
            .libraries
            .iter()
            .any(|l| l.name == "optifine:OptiFine:1.21.4_HD_U_J2")
    );
    assert!(
        merged
            .libraries
            .iter()
            .any(|l| l.name == "net.fabricmc:fabric-loader:0.16.10")
    );
    assert!(
        merged
            .libraries
            .iter()
            .any(|l| l.name == "com.mojang:brigadier:1.3.10")
    );

    let _ = fs::remove_dir_all(&versions_dir);
    Ok(())
}

#[test]
fn rejects_cycles_excessive_depth_and_traversal() -> Result<()> {
    let self_cycle =
        VersionMetadata::from_json_str(r#"{"id":"a","inheritsFrom":"a","mainClass":"m"}"#)?;
    let err = resolve_version_with_loader(&self_cycle, |_| Ok(self_cycle.clone()));
    assert!(matches!(err, Err(CoreError::InvalidMetadata { .. })));

    let node_a =
        VersionMetadata::from_json_str(r#"{"id":"a","inheritsFrom":"b","mainClass":"m"}"#)?;
    let node_b =
        VersionMetadata::from_json_str(r#"{"id":"b","inheritsFrom":"a","mainClass":"m"}"#)?;
    let err = resolve_version_with_loader(&node_a, |id| {
        if id == "b" {
            Ok(node_b.clone())
        } else {
            Ok(node_a.clone())
        }
    });
    assert!(matches!(err, Err(CoreError::InvalidMetadata { .. })));

    let root_deep =
        VersionMetadata::from_json_str(r#"{"id":"v0","inheritsFrom":"v1","mainClass":"m"}"#)?;
    let err = resolve_version_with_loader(&root_deep, |id| {
        let num: usize = id.trim_start_matches('v').parse().unwrap_or(0);
        let next = if num <= MAX_INHERITANCE_DEPTH + 2 {
            Some(format!("v{}", num + 1))
        } else {
            None
        };
        Ok(VersionMetadata {
            id: id.to_owned(),
            inherits_from: next,
            jar: None,
            version_type: None,
            main_class: "m".to_owned(),
            minecraft_arguments: None,
            arguments: None,
            asset_index: None,
            assets: None,
            downloads: None,
            java_version: None,
            libraries: Vec::new(),
            compliance_level: None,
            time: None,
            release_time: None,
        })
    });
    assert!(matches!(err, Err(CoreError::InvalidMetadata { .. })));

    let evil = VersionMetadata::from_json_str(
        r#"{"id":"evil","inheritsFrom":"../secret","mainClass":"m"}"#,
    )?;
    let err = resolve_version_with_loader(&evil, |_| Ok(evil.clone()));
    assert!(matches!(err, Err(CoreError::InvalidMetadata { .. })));
    Ok(())
}
