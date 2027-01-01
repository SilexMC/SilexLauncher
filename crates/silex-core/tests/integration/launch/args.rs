//! JVM 与游戏参数模板引擎集成测试。
//!
//! 覆盖老版 1.8.9（`minecraftArguments` + Java 8 + 离线）、新版 1.21.4（`arguments.{jvm,game}`
//! + Java 21 + 微软正版）与 Yggdrasil 外置登录（`authlib-injector` 前置注入）及全链路脱敏校验。

use std::path::PathBuf;

use mc_authkit::SecretToken;
use silex_core::auth::{AccountKind, AccountSummary};
use silex_core::config::StorageLayout;
use silex_core::error::{CoreError, Result};
use silex_core::instance::{
    InstanceConfig, InstanceManifest, InstanceRecord, LoaderSpec, ResolvedInstanceSettings,
};
use silex_core::java::{JavaArch, JavaInstallation};
use silex_core::launch::{
    AuthlibInjectorSpec, DEFAULT_LAUNCHER_NAME, LaunchAuthContext, LaunchCommand, LaunchOptions,
    build_launch_command,
};
use silex_core::minecraft::{
    OsArch, OsName, RuleContext, VersionMetadata, merge_version_metadata,
    version_supports_quick_play,
};
use silex_core::sys::REDACTED_PLACEHOLDER;
use uuid::Uuid;

/// 脱敏精简版 1.8.9 元数据夹具（老版 `minecraftArguments`、缺失 `javaVersion`、旧版 `natives`）。
const FIXTURE_1_8_9: &str = r#"{
    "id": "1.8.9",
    "type": "release",
    "mainClass": "net.minecraft.client.main.Main",
    "minecraftArguments": "--username ${auth_player_name} --version ${version_name} --gameDir ${game_directory} --assetsDir ${assets_root} --assetIndex ${assets_index_name} --uuid ${auth_uuid} --accessToken ${auth_access_token} --userProperties ${user_properties} --userType ${user_type}",
    "assets": "1.8",
    "libraries": [
        {
            "name": "com.mojang:netty:1.8.8",
            "downloads": {
                "artifact": {
                    "path": "com/mojang/netty/1.8.8/netty-1.8.8.jar"
                }
            }
        },
        {
            "name": "com.mojang:netty:1.8.8",
            "downloads": {
                "artifact": {
                    "path": "com/mojang/netty/1.8.8/netty-1.8.8.jar"
                }
            }
        },
        {
            "name": "org.lwjgl.lwjgl:lwjgl-platform:2.9.4-nightly-20150209",
            "natives": {
                "linux": "natives-linux",
                "osx": "natives-osx",
                "windows": "natives-windows-${arch}"
            },
            "extract": { "exclude": ["META-INF/"] }
        }
    ]
}"#;

/// 脱敏精简版 1.21.4 元数据夹具（新版 `arguments.{jvm,game}`、`javaVersion: 21` 与平台/特性规则）。
const FIXTURE_1_21_4: &str = r#"{
    "id": "1.21.4",
    "type": "release",
    "mainClass": "net.minecraft.client.main.Main",
    "assets": "19",
    "javaVersion": {
        "component": "java-runtime-delta",
        "majorVersion": 21
    },
    "arguments": {
        "game": [
            "--username", "${auth_player_name}",
            "--version", "${version_name}",
            "--gameDir", "${game_directory}",
            "--assetsDir", "${assets_root}",
            "--assetIndex", "${assets_index_name}",
            "--uuid", "${auth_uuid}",
            "--accessToken", "${auth_access_token}",
            "--clientId", "${clientid}",
            "--xuid", "${auth_xuid}",
            "--userType", "${user_type}",
            "--versionType", "${version_type}",
            {
                "rules": [{ "action": "allow", "features": { "is_demo_user": true } }],
                "value": "--demo"
            },
            {
                "rules": [{ "action": "allow", "features": { "has_custom_resolution": true } }],
                "value": ["--width", "${resolution_width}", "--height", "${resolution_height}"]
            }
        ],
        "jvm": [
            {
                "rules": [{ "action": "allow", "os": { "name": "osx" } }],
                "value": ["-XstartOnFirstThread"]
            },
            {
                "rules": [{ "action": "allow", "os": { "name": "windows" } }],
                "value": "-XX:HeapDumpPath=MojangTricksIntelDriversForPerformance_javaw.exe_minecraft.exe.heapdump"
            },
            "-Djava.library.path=${natives_directory}",
            "-Dminecraft.launcher.brand=${launcher_name}",
            "-Dminecraft.launcher.version=${launcher_version}",
            "-cp",
            "${classpath}"
        ]
    },
    "libraries": [
        {
            "name": "com.mojang:brigadier:1.3.10",
            "downloads": {
                "artifact": { "path": "com/mojang/brigadier/1.3.10/brigadier-1.3.10.jar" }
            }
        },
        {
            "name": "org.lwjgl:lwjgl:3.3.3:natives-linux",
            "downloads": {
                "artifact": { "path": "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-linux.jar" }
            },
            "rules": [{ "action": "allow", "os": { "name": "linux" } }]
        },
        {
            "name": "com.google.guava:guava:33.3.1-jre",
            "downloads": {
                "artifact": { "path": "com/google/guava/guava/33.3.1-jre/guava-33.3.1-jre.jar" }
            }
        }
    ]
}"#;

fn sample_java(major: u32, executable: &str) -> JavaInstallation {
    JavaInstallation {
        executable: PathBuf::from(executable),
        raw_version: format!("{major}.0.1"),
        major_version: major,
        vendor: Some("Eclipse Adoptium".to_owned()),
        arch: JavaArch::X64,
    }
}

fn sample_instance(game_dir: &str) -> ResolvedInstanceSettings {
    ResolvedInstanceSettings {
        game_dir: PathBuf::from(game_dir),
        isolated: true,
        java_path: None,
        min_memory_mb: 512,
        max_memory_mb: 2048,
        window_width: 1280,
        window_height: 720,
        custom_jvm_args: vec!["-XX:+UseG1GC".to_owned()],
    }
}

fn arg_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1].as_str())
}

#[test]
fn legacy_1_8_9_offline_builds_default_jvm_args_and_rejects_java_21() -> Result<()> {
    let version = VersionMetadata::from_json_str(FIXTURE_1_8_9)?;
    let profile_uuid = Uuid::nil();
    let account = AccountSummary {
        record_id: Uuid::new_v4(),
        username: "OfflineSteve".to_owned(),
        profile_uuid,
        kind: AccountKind::Offline,
        skin_url: None,
        token_expires_at: None,
        offline_skin_id: None,
        offline_skin_variant: None,
    };

    let options = LaunchOptions {
        mc_root: PathBuf::from(r"C:\Games\.minecraft"),
        version,
        instance: sample_instance(r"C:\Games\.minecraft\versions\1.8.9"),
        java: sample_java(8, r"C:\Java\jdk8\bin\java.exe"),
        auth: LaunchAuthContext {
            account,
            access_token: None,
            authlib_injector: None,
        },
        natives_dir: PathBuf::from(r"C:\Games\.minecraft\versions\1.8.9\natives"),
        rule_context: RuleContext::for_platform(OsName::Windows, OsArch::X64),
        launcher_name: DEFAULT_LAUNCHER_NAME.to_owned(),
        launcher_version: "0.1.0".to_owned(),
        quick_play_singleplayer: None,
        custom_version_type: None,
        fullscreen: false,
        extra_game_args: Vec::new(),
        lock_memory: false,
    };

    let cmd = build_launch_command(&options)?;
    assert_eq!(cmd.program(), PathBuf::from(r"C:\Java\jdk8\bin\java.exe"));
    assert_eq!(
        cmd.working_dir(),
        PathBuf::from(r"C:\Games\.minecraft\versions\1.8.9")
    );

    let args = cmd.raw_args();
    assert_eq!(args[0], "-Xms512m");
    assert_eq!(args[1], "-Xmx2048m");
    assert_eq!(args[2], "-XX:+UseG1GC");
    assert!(args.iter().any(|a| {
        a == &format!(
            "-Djava.library.path={}",
            options.natives_dir.to_string_lossy()
        )
    }));

    let cp = arg_value(args, "-cp");
    assert!(cp.is_some());
    if let Some(cp) = cp {
        let entries: Vec<&str> = cp.split(';').collect();
        assert_eq!(entries.len(), 2, "classpath 应去重且不包含 natives: {cp}");
        assert!(entries[0].contains("netty-1.8.8.jar"));
        assert!(entries[1].ends_with("1.8.9.jar"));
        assert!(!entries.iter().any(|e| e.contains("natives")));
    }

    assert_eq!(arg_value(args, "--username"), Some("OfflineSteve"));
    assert_eq!(arg_value(args, "--accessToken"), Some("0"));
    assert_eq!(arg_value(args, "--userType"), Some("legacy"));
    assert_eq!(arg_value(args, "--assetIndex"), Some("1.8"));
    assert_eq!(
        arg_value(args, "--uuid"),
        Some(profile_uuid.simple().to_string().as_str())
    );
    assert_eq!(arg_value(args, "--width"), Some("1280"));
    assert_eq!(arg_value(args, "--height"), Some("720"));

    // 验证 macOS 下老版自动追加 -XstartOnFirstThread 并采用 ':' 分隔符
    let mut mac_options = options.clone();
    mac_options.rule_context = RuleContext::for_platform(OsName::Osx, OsArch::Arm64);
    let mac_cmd = build_launch_command(&mac_options)?;
    assert!(
        mac_cmd
            .raw_args()
            .iter()
            .any(|a| a == "-XstartOnFirstThread")
    );
    if let Some(mac_cp) = arg_value(mac_cmd.raw_args(), "-cp") {
        assert!(mac_cp.contains(':'));
    }

    // 传入 Java 21 启动 1.8.9 必须被拒绝
    let mut bad_java_options = options;
    bad_java_options.java = sample_java(21, r"C:\Java\jdk21\bin\java.exe");
    let err = build_launch_command(&bad_java_options);
    assert!(matches!(
        err,
        Err(CoreError::JavaVersionMismatch {
            required: 8,
            found: 21
        })
    ));

    Ok(())
}

fn assert_modern_linux_classpath(raw: &[String]) {
    let cp = arg_value(raw, "-cp");
    assert!(cp.is_some());
    if let Some(cp) = cp {
        let entries: Vec<&str> = cp.split(':').collect();
        assert_eq!(
            entries.len(),
            4,
            "Linux 1.19+ classpath 应包含 natives-*.jar 并使用 ':' 连接: {cp}"
        );
        assert!(entries[0].contains("brigadier-1.3.10.jar"));
        assert!(entries[1].contains("lwjgl-3.3.3-natives-linux.jar"));
        assert!(entries[2].contains("guava-33.3.1-jre.jar"));
        assert!(entries[3].ends_with("1.21.4.jar"));
    }
}

fn assert_command_redacts_secret(cmd: &LaunchCommand, secret_str: &str) {
    let sanitized = cmd.sanitized_args();
    assert_eq!(
        arg_value(&sanitized, "--accessToken"),
        Some(REDACTED_PLACEHOLDER)
    );
    assert!(!sanitized.iter().any(|a| a.contains(secret_str)));

    let preview = cmd.redacted_command_line();
    assert!(!preview.contains(secret_str));
    assert!(preview.contains(REDACTED_PLACEHOLDER));
    assert!(preview.contains("\"/usr/lib/jvm/jdk 21/bin/java\""));

    let debug_output = format!("{cmd:?}");
    assert!(!debug_output.contains(secret_str));
    assert!(debug_output.contains(REDACTED_PLACEHOLDER));

    let log_cleaned = cmd.sanitizer().sanitize(&format!("token={secret_str}"));
    assert!(!log_cleaned.contains(secret_str));
    assert!(log_cleaned.contains(REDACTED_PLACEHOLDER));
}

#[test]
fn modern_1_21_4_microsoft_expands_rules_and_redacts_token_everywhere() -> Result<()> {
    let version = VersionMetadata::from_json_str(FIXTURE_1_21_4)?;
    let secret_str = "eyJhbGciOiJSUzI1NiJ9.super_secret_msa_payload_12345.signature_abcdef";
    let account = AccountSummary {
        record_id: Uuid::new_v4(),
        username: "AlexPro".to_owned(),
        profile_uuid: Uuid::new_v4(),
        kind: AccountKind::Microsoft,
        skin_url: None,
        token_expires_at: None,
        offline_skin_id: None,
        offline_skin_variant: None,
    };

    let options = LaunchOptions {
        mc_root: PathBuf::from("/home/player/my mc"),
        version,
        instance: sample_instance("/home/player/my mc/versions/1.21.4"),
        java: sample_java(21, "/usr/lib/jvm/jdk 21/bin/java"),
        auth: LaunchAuthContext {
            account,
            access_token: Some(SecretToken::new(secret_str)),
            authlib_injector: None,
        },
        natives_dir: PathBuf::from("/home/player/my mc/versions/1.21.4/natives"),
        rule_context: RuleContext::for_platform(OsName::Linux, OsArch::X64),
        launcher_name: DEFAULT_LAUNCHER_NAME.to_owned(),
        launcher_version: "0.1.0-alpha.0".to_owned(),
        quick_play_singleplayer: None,
        custom_version_type: None,
        fullscreen: false,
        extra_game_args: Vec::new(),
        lock_memory: false,
    };

    let cmd = build_launch_command(&options)?;
    let raw = cmd.raw_args();

    // Linux 平台下不应包含 Windows 或 macOS 专属 JVM 参数
    assert!(!raw.iter().any(|a| a == "-XstartOnFirstThread"));
    assert!(!raw.iter().any(|a| a.contains("HeapDumpPath")));
    assert!(!raw.iter().any(|a| a == "--demo"));
    assert!(
        raw.iter()
            .any(|a| a == "-Dminecraft.launcher.brand=SilexLauncher")
    );
    assert!(
        raw.iter()
            .any(|a| a == "-Dminecraft.launcher.version=0.1.0-alpha.0")
    );

    assert_modern_linux_classpath(raw);

    assert_eq!(arg_value(raw, "--userType"), Some("msa"));
    assert_eq!(arg_value(raw, "--accessToken"), Some(secret_str));
    // 已由 has_custom_resolution 展开，不得重复追加
    assert_eq!(raw.iter().filter(|a| a.as_str() == "--width").count(), 1);
    assert_eq!(raw.iter().filter(|a| a.as_str() == "--height").count(), 1);
    assert_eq!(arg_value(raw, "--width"), Some("1280"));
    assert_eq!(arg_value(raw, "--height"), Some("720"));

    // 全链路脱敏防泄露校验
    assert_command_redacts_secret(&cmd, secret_str);

    Ok(())
}

#[test]
fn modern_1_21_4_yggdrasil_prepends_authlib_injector_and_requires_spec() -> Result<()> {
    let version = VersionMetadata::from_json_str(FIXTURE_1_21_4)?;
    let api_root = "https://littleskin.cn/api/yggdrasil/".to_owned();
    let prefetched = "eyJtZXRhIjp7fX0=".to_owned();
    let ygg_token = "yggdrasil_real_access_token_987654";

    let account = AccountSummary {
        record_id: Uuid::new_v4(),
        username: "SkinPlayer".to_owned(),
        profile_uuid: Uuid::new_v4(),
        kind: AccountKind::Yggdrasil {
            api_root: api_root.clone(),
            prefetched_base64: Some(prefetched.clone()),
        },
        skin_url: None,
        token_expires_at: None,
        offline_skin_id: None,
        offline_skin_variant: None,
    };

    let injector =
        AuthlibInjectorSpec::from_account(&account, PathBuf::from("/cache/authlib-injector.jar"));
    assert!(injector.is_some());

    let mut options = LaunchOptions {
        mc_root: PathBuf::from("/mc"),
        version,
        instance: sample_instance("/mc/versions/1.21.4"),
        java: sample_java(21, "/usr/bin/java"),
        auth: LaunchAuthContext {
            account,
            access_token: Some(SecretToken::new(ygg_token)),
            authlib_injector: injector,
        },
        natives_dir: PathBuf::from("/mc/versions/1.21.4/natives"),
        rule_context: RuleContext::for_platform(OsName::Linux, OsArch::X64),
        launcher_name: DEFAULT_LAUNCHER_NAME.to_owned(),
        launcher_version: "0.1.0".to_owned(),
        quick_play_singleplayer: None,
        custom_version_type: None,
        fullscreen: false,
        extra_game_args: Vec::new(),
        lock_memory: false,
    };

    let cmd = build_launch_command(&options)?;
    let raw = cmd.raw_args();

    // authlib-injector 参数必须位于 JVM 参数最前端
    assert_eq!(
        raw[0],
        format!("-javaagent:/cache/authlib-injector.jar={api_root}")
    );
    assert_eq!(
        raw[1],
        format!("-Dauthlibinjector.yggdrasil.prefetched={prefetched}")
    );
    assert_eq!(raw[2], "-Xms512m");
    assert_eq!(raw[3], "-Xmx2048m");
    assert_eq!(arg_value(raw, "--userType"), Some("mojang"));
    assert_eq!(arg_value(raw, "--accessToken"), Some(ygg_token));

    assert!(!cmd.redacted_command_line().contains(ygg_token));
    assert!(!format!("{cmd:?}").contains(ygg_token));

    // 缺少 authlib_injector 规格时必须报错
    options.auth.authlib_injector = None;
    let err = build_launch_command(&options);
    assert!(matches!(err, Err(CoreError::InvalidConfig { .. })));

    Ok(())
}

#[test]
fn online_accounts_reject_missing_or_blank_access_token() -> Result<()> {
    let version = VersionMetadata::from_json_str(FIXTURE_1_21_4)?;
    let ms_account = AccountSummary {
        record_id: Uuid::new_v4(),
        username: "AlexPro".to_owned(),
        profile_uuid: Uuid::new_v4(),
        kind: AccountKind::Microsoft,
        skin_url: None,
        token_expires_at: None,
        offline_skin_id: None,
        offline_skin_variant: None,
    };

    let mut ms_options = LaunchOptions {
        mc_root: PathBuf::from("/mc"),
        version: version.clone(),
        instance: sample_instance("/mc/versions/1.21.4"),
        java: sample_java(21, "/usr/bin/java"),
        auth: LaunchAuthContext {
            account: ms_account,
            access_token: None,
            authlib_injector: None,
        },
        natives_dir: PathBuf::from("/mc/versions/1.21.4/natives"),
        rule_context: RuleContext::for_platform(OsName::Linux, OsArch::X64),
        launcher_name: DEFAULT_LAUNCHER_NAME.to_owned(),
        launcher_version: "0.1.0".to_owned(),
        quick_play_singleplayer: None,
        custom_version_type: None,
        fullscreen: false,
        extra_game_args: Vec::new(),
        lock_memory: false,
    };
    assert!(matches!(
        build_launch_command(&ms_options),
        Err(CoreError::InvalidConfig { .. })
    ));

    ms_options.auth.access_token = Some(SecretToken::new("   \t "));
    assert!(matches!(
        build_launch_command(&ms_options),
        Err(CoreError::InvalidConfig { .. })
    ));

    let ygg_account = AccountSummary {
        record_id: Uuid::new_v4(),
        username: "SkinPlayer".to_owned(),
        profile_uuid: Uuid::new_v4(),
        kind: AccountKind::Yggdrasil {
            api_root: "https://littleskin.cn/api/yggdrasil/".to_owned(),
            prefetched_base64: None,
        },
        skin_url: None,
        token_expires_at: None,
        offline_skin_id: None,
        offline_skin_variant: None,
    };
    let injector =
        AuthlibInjectorSpec::from_account(&ygg_account, PathBuf::from("/cache/authlib.jar"));
    let ygg_options = LaunchOptions {
        mc_root: PathBuf::from("/mc"),
        version,
        instance: sample_instance("/mc/versions/1.21.4"),
        java: sample_java(21, "/usr/bin/java"),
        auth: LaunchAuthContext {
            account: ygg_account,
            access_token: None,
            authlib_injector: injector,
        },
        natives_dir: PathBuf::from("/mc/versions/1.21.4/natives"),
        rule_context: RuleContext::for_platform(OsName::Linux, OsArch::X64),
        launcher_name: DEFAULT_LAUNCHER_NAME.to_owned(),
        launcher_version: "0.1.0".to_owned(),
        quick_play_singleplayer: None,
        custom_version_type: None,
        fullscreen: false,
        extra_game_args: Vec::new(),
        lock_memory: false,
    };
    assert!(matches!(
        build_launch_command(&ygg_options),
        Err(CoreError::InvalidConfig { .. })
    ));

    Ok(())
}

#[test]
fn rejects_unsafe_version_id_and_skips_zero_window_resolution_fallback() -> Result<()> {
    let mut version = VersionMetadata::from_json_str(FIXTURE_1_8_9)?;
    let account = AccountSummary {
        record_id: Uuid::new_v4(),
        username: "OfflineSteve".to_owned(),
        profile_uuid: Uuid::nil(),
        kind: AccountKind::Offline,
        skin_url: None,
        token_expires_at: None,
        offline_skin_id: None,
        offline_skin_variant: None,
    };

    for bad_id in [
        "../evil",
        "1.8.9/sub",
        r"1.8.9\sub",
        "",
        ".",
        "bad\0id",
        "CON",
        "NUL.txt",
        "1.21.4.",
    ] {
        version.id = bad_id.to_owned();
        let options = LaunchOptions {
            mc_root: PathBuf::from("/mc"),
            version: version.clone(),
            instance: sample_instance("/mc/versions/1.8.9"),
            java: sample_java(8, "/usr/bin/java"),
            auth: LaunchAuthContext {
                account: account.clone(),
                access_token: None,
                authlib_injector: None,
            },
            natives_dir: PathBuf::from("/mc/versions/1.8.9/natives"),
            rule_context: RuleContext::for_platform(OsName::Linux, OsArch::X64),
            launcher_name: DEFAULT_LAUNCHER_NAME.to_owned(),
            launcher_version: "0.1.0".to_owned(),
            quick_play_singleplayer: None,
            custom_version_type: None,
            fullscreen: false,
            extra_game_args: Vec::new(),
            lock_memory: false,
        };
        assert!(
            matches!(
                build_launch_command(&options),
                Err(CoreError::InvalidMetadata { .. })
            ),
            "expected InvalidMetadata for version id '{bad_id}'"
        );
    }

    // 窗口宽高为 0 时，兜底逻辑不应追加 --width / --height
    version.id = "1.8.9".to_owned();
    let mut instance = sample_instance("/mc/versions/1.8.9");
    instance.window_width = 0;
    instance.window_height = 0;
    let options = LaunchOptions {
        mc_root: PathBuf::from("/mc"),
        version,
        instance,
        java: sample_java(8, "/usr/bin/java"),
        auth: LaunchAuthContext {
            account,
            access_token: None,
            authlib_injector: None,
        },
        natives_dir: PathBuf::from("/mc/versions/1.8.9/natives"),
        rule_context: RuleContext::for_platform(OsName::Linux, OsArch::X64),
        launcher_name: DEFAULT_LAUNCHER_NAME.to_owned(),
        launcher_version: "0.1.0".to_owned(),
        quick_play_singleplayer: None,
        custom_version_type: None,
        fullscreen: false,
        extra_game_args: Vec::new(),
        lock_memory: false,
    };
    let cmd = build_launch_command(&options)?;
    assert!(!cmd.raw_args().iter().any(|a| a == "--width"));
    assert!(!cmd.raw_args().iter().any(|a| a == "--height"));

    Ok(())
}

#[test]
fn quick_play_singleplayer_supports_rule_expansion_fallback_and_validation() -> Result<()> {
    assert!(version_supports_quick_play("1.20"));
    assert!(version_supports_quick_play("1.20.1"));
    assert!(version_supports_quick_play("1.21.4"));
    assert!(version_supports_quick_play("1.20-pre1"));
    assert!(version_supports_quick_play("26.1"));
    assert!(version_supports_quick_play("23w14a"));
    assert!(version_supports_quick_play("24w14a"));
    assert!(!version_supports_quick_play("1.8.9"));
    assert!(!version_supports_quick_play("1.12.2"));
    assert!(!version_supports_quick_play("1.19.4"));
    assert!(!version_supports_quick_play("23w13a"));
    assert!(!version_supports_quick_play("22w11a"));
    assert!(!version_supports_quick_play(""));

    let offline = AccountSummary {
        record_id: Uuid::new_v4(),
        username: "QuickPlayer".to_owned(),
        profile_uuid: Uuid::nil(),
        kind: AccountKind::Offline,
        skin_url: None,
        token_expires_at: None,
        offline_skin_id: None,
        offline_skin_variant: None,
    };

    // 1. 元数据声明 is_quick_play_singleplayer 规则时，通过规则展开且不重复
    let qp_fixture = r#"{
        "id": "1.21.4",
        "type": "release",
        "mainClass": "net.minecraft.client.main.Main",
        "assets": "19",
        "javaVersion": { "majorVersion": 21 },
        "arguments": {
            "game": [
                "--username", "${auth_player_name}",
                "--version", "${version_name}",
                {
                    "rules": [{ "action": "allow", "features": { "is_quick_play_singleplayer": true } }],
                    "value": ["--quickPlaySingleplayer", "${quickPlaySingleplayer}"]
                }
            ],
            "jvm": ["-cp", "${classpath}"]
        }
    }"#;
    let qp_ver = VersionMetadata::from_json_str(qp_fixture)?;
    let opts = LaunchOptions {
        mc_root: PathBuf::from("/mc"),
        version: qp_ver,
        instance: sample_instance("/mc/instances/demo"),
        java: sample_java(21, "/usr/bin/java"),
        auth: LaunchAuthContext {
            account: offline,
            access_token: None,
            authlib_injector: None,
        },
        natives_dir: PathBuf::from("/mc/instances/demo/natives"),
        rule_context: RuleContext::for_platform(OsName::Linux, OsArch::X64),
        launcher_name: DEFAULT_LAUNCHER_NAME.to_owned(),
        launcher_version: "0.2.0".to_owned(),
        quick_play_singleplayer: None,
        custom_version_type: None,
        fullscreen: false,
        extra_game_args: Vec::new(),
        lock_memory: false,
    }
    .with_quick_play_singleplayer("MyWorld");
    let cmd = build_launch_command(&opts)?;
    assert_eq!(
        cmd.raw_args()
            .iter()
            .filter(|a| a.as_str() == "--quickPlaySingleplayer")
            .count(),
        1
    );
    assert_eq!(
        arg_value(cmd.raw_args(), "--quickPlaySingleplayer"),
        Some("MyWorld")
    );

    // 2. 1.21.4 但无规则块时，兜底追加 --quickPlaySingleplayer <folder>
    let plain_modern = VersionMetadata::from_json_str(FIXTURE_1_21_4)?;
    let mut fallback_opts = opts.clone();
    fallback_opts.version = plain_modern;
    fallback_opts.quick_play_singleplayer = Some("Survival_2026".to_owned());
    let fallback_cmd = build_launch_command(&fallback_opts)?;
    assert_eq!(
        fallback_cmd
            .raw_args()
            .iter()
            .filter(|a| a.as_str() == "--quickPlaySingleplayer")
            .count(),
        1
    );
    assert_eq!(
        arg_value(fallback_cmd.raw_args(), "--quickPlaySingleplayer"),
        Some("Survival_2026")
    );

    // 3. 1.8.9 请求 QuickPlay 必须拒绝
    let legacy_ver = VersionMetadata::from_json_str(FIXTURE_1_8_9)?;
    let mut legacy_opts = opts.clone();
    legacy_opts.version = legacy_ver;
    legacy_opts.java = sample_java(8, "/usr/bin/java8");
    assert!(matches!(
        build_launch_command(&legacy_opts),
        Err(CoreError::InvalidConfig { .. })
    ));

    // 4. 非法世界目录名必须拒绝
    for bad_world in [
        "",
        "   ",
        "../evil",
        "a/b",
        r"a\b",
        "bad\nname",
        "bad\0name",
    ] {
        let mut bad_opts = opts.clone();
        bad_opts.quick_play_singleplayer = Some(bad_world.to_owned());
        assert!(
            matches!(
                build_launch_command(&bad_opts),
                Err(CoreError::InvalidConfig { .. })
            ),
            "expected rejection for world folder {bad_world:?}"
        );
    }

    Ok(())
}

#[test]
fn for_instance_clamps_memory_bounds_consistently() -> Result<()> {
    let layout = StorageLayout::new("/tmp/silex-clamp-test");
    let version = VersionMetadata::from_json_str(FIXTURE_1_21_4)?;
    let auth = LaunchAuthContext {
        account: AccountSummary {
            record_id: Uuid::new_v4(),
            username: "ClampPlayer".to_owned(),
            profile_uuid: Uuid::nil(),
            kind: AccountKind::Offline,
            skin_url: None,
            token_expires_at: None,
            offline_skin_id: None,
            offline_skin_variant: None,
        },
        access_token: None,
        authlib_injector: None,
    };

    let make_record = |overrides: InstanceConfig| InstanceRecord {
        manifest: InstanceManifest {
            id: "clamp-demo".to_owned(),
            name: "Clamp Demo".to_owned(),
            mc_version: "1.21.4".to_owned(),
            loader: LoaderSpec::vanilla(),
            icon_path: None,
            created_at: 0,
            last_played_at: None,
            play_time_secs: 0,
            overrides,
        },
        instance_dir: layout.instance_dir("clamp-demo"),
    };

    let high_min = make_record(InstanceConfig {
        min_memory_mb: Some(4096),
        max_memory_mb: None,
        ..InstanceConfig::default()
    });
    let high_opts = LaunchOptions::for_instance(
        &layout,
        &high_min,
        version.clone(),
        sample_java(21, "/usr/bin/java"),
        auth.clone(),
        RuleContext::for_platform(OsName::Linux, OsArch::X64),
    )?
    .with_launcher_version("0.2.0");
    assert_eq!(high_opts.instance.min_memory_mb, 4096);
    assert_eq!(high_opts.instance.max_memory_mb, 4096);

    let low_max = make_record(InstanceConfig {
        min_memory_mb: None,
        max_memory_mb: Some(256),
        ..InstanceConfig::default()
    });
    let low_opts = LaunchOptions::for_instance(
        &layout,
        &low_max,
        version,
        sample_java(21, "/usr/bin/java"),
        auth,
        RuleContext::for_platform(OsName::Linux, OsArch::X64),
    )?
    .with_launcher_version("0.2.0");
    assert_eq!(low_opts.instance.min_memory_mb, 256);
    assert_eq!(low_opts.instance.max_memory_mb, 256);

    Ok(())
}

/// 精简版 1.21.1 原版父元数据，用于验证 NeoForge / Forge / Fabric 继承合并后的 Classpath 行为。
const FIXTURE_VANILLA_1_21_1: &str = r#"{
    "id": "1.21.1",
    "type": "release",
    "mainClass": "net.minecraft.client.main.Main",
    "assets": "17",
    "javaVersion": { "majorVersion": 21 },
    "arguments": {
        "game": ["--username", "${auth_player_name}", "--version", "${version_name}"],
        "jvm": ["-Djava.library.path=${natives_directory}", "-cp", "${classpath}"]
    },
    "libraries": [
        {
            "name": "com.mojang:brigadier:1.3.10",
            "downloads": {
                "artifact": { "path": "com/mojang/brigadier/1.3.10/brigadier-1.3.10.jar" }
            }
        }
    ]
}"#;

fn loader_launch_options(version: VersionMetadata) -> LaunchOptions {
    LaunchOptions {
        mc_root: PathBuf::from("/mc"),
        version,
        instance: sample_instance("/mc/instances/loader"),
        java: sample_java(21, "/usr/bin/java"),
        auth: LaunchAuthContext {
            account: AccountSummary {
                record_id: Uuid::new_v4(),
                username: "ModPlayer".to_owned(),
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
        natives_dir: PathBuf::from("/mc/instances/loader/natives"),
        rule_context: RuleContext::for_platform(OsName::Linux, OsArch::X64),
        launcher_name: DEFAULT_LAUNCHER_NAME.to_owned(),
        launcher_version: "0.2.0".to_owned(),
        quick_play_singleplayer: None,
        custom_version_type: None,
        fullscreen: false,
        extra_game_args: Vec::new(),
        lock_memory: false,
    }
}

#[test]
fn neoforge_1_21_1_omits_vanilla_jar_and_normalizes_ignore_list() -> Result<()> {
    let parent = VersionMetadata::from_json_str(FIXTURE_VANILLA_1_21_1)?;
    let child = VersionMetadata::from_json_str(
        r#"{
            "id": "neoforge-21.1.269",
            "inheritsFrom": "1.21.1",
            "type": "release",
            "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
            "arguments": {
                "game": ["--launchTarget", "forgeclient"],
                "jvm": ["-DignoreList=client-extra,${version_name}.jar"]
            },
            "libraries": [
                {
                    "name": "cpw.mods:bootstraplauncher:2.0.2",
                    "downloads": {
                        "artifact": { "path": "cpw/mods/bootstraplauncher/2.0.2/bootstraplauncher-2.0.2.jar" }
                    }
                }
            ]
        }"#,
    )?;
    let merged = merge_version_metadata(&parent, &child)?;
    let cmd = build_launch_command(&loader_launch_options(merged))?;
    let raw = cmd.raw_args();

    let cp = arg_value(raw, "-cp").unwrap_or_default();
    let entries: Vec<&str> = cp.split(':').collect();
    assert!(
        !entries.iter().any(|e| e.ends_with("1.21.1.jar")),
        "cp={cp}"
    );
    assert!(
        !entries.iter().any(|e| e.ends_with("neoforge-21.1.269.jar")),
        "cp={cp}"
    );
    assert!(
        entries
            .iter()
            .any(|e| e.contains("bootstraplauncher-2.0.2.jar"))
    );
    assert!(entries.iter().any(|e| e.contains("brigadier-1.3.10.jar")));

    let ignore_list = raw
        .iter()
        .find_map(|a| a.strip_prefix("-DignoreList="))
        .unwrap_or_default();
    let ignored: Vec<&str> = ignore_list.split(',').collect();
    assert!(
        ignored.contains(&"neoforge-21.1.269.jar"),
        "ignore={ignore_list}"
    );
    assert!(ignored.contains(&"1.21.1.jar"), "ignore={ignore_list}");
    Ok(())
}

#[test]
fn modern_forge_omits_vanilla_jar_and_normalizes_ignore_list() -> Result<()> {
    let parent = VersionMetadata::from_json_str(FIXTURE_VANILLA_1_21_1)?;
    for main_class in [
        "net.minecraftforge.bootstrap.ForgeBootstrap",
        "cpw.mods.bootstraplauncher.BootstrapLauncher",
    ] {
        let child = VersionMetadata::from_json_str(&format!(
            r#"{{
                "id": "1.21.1-forge-52.0.1",
                "inheritsFrom": "1.21.1",
                "type": "release",
                "mainClass": "{main_class}",
                "arguments": {{
                    "game": ["--launchTarget", "forge_client"],
                    "jvm": ["-DignoreList=client-extra,${{version_name}}.jar"]
                }},
                "libraries": [
                    {{
                        "name": "net.minecraftforge:bootstrap:2.1.3",
                        "downloads": {{
                            "artifact": {{ "path": "net/minecraftforge/bootstrap/2.1.3/bootstrap-2.1.3.jar" }}
                        }}
                    }}
                ]
            }}"#
        ))?;
        let merged = merge_version_metadata(&parent, &child)?;
        let cmd = build_launch_command(&loader_launch_options(merged))?;
        let raw = cmd.raw_args();

        let cp = arg_value(raw, "-cp").unwrap_or_default();
        let entries: Vec<&str> = cp.split(':').collect();
        assert!(
            !entries.iter().any(|e| e.ends_with("1.21.1.jar")),
            "cp={cp}"
        );
        assert!(entries.iter().any(|e| e.contains("bootstrap-2.1.3.jar")));
        assert!(entries.iter().any(|e| e.contains("brigadier-1.3.10.jar")));

        let ignore_list = raw
            .iter()
            .find_map(|a| a.strip_prefix("-DignoreList="))
            .unwrap_or_default();
        let ignored: Vec<&str> = ignore_list.split(',').collect();
        assert!(ignored.contains(&"1.21.1-forge-52.0.1.jar"));
        assert!(ignored.contains(&"1.21.1.jar"));
    }
    Ok(())
}

#[test]
fn fabric_1_21_1_keeps_vanilla_client_jar_on_classpath() -> Result<()> {
    let parent = VersionMetadata::from_json_str(FIXTURE_VANILLA_1_21_1)?;
    let child = VersionMetadata::from_json_str(
        r#"{
            "id": "fabric-loader-0.16.10-1.21.1",
            "inheritsFrom": "1.21.1",
            "type": "release",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "libraries": [
                {
                    "name": "net.fabricmc:fabric-loader:0.16.10",
                    "downloads": {
                        "artifact": { "path": "net/fabricmc/fabric-loader/0.16.10/fabric-loader-0.16.10.jar" }
                    }
                }
            ]
        }"#,
    )?;
    let merged = merge_version_metadata(&parent, &child)?;
    let cmd = build_launch_command(&loader_launch_options(merged))?;
    let cp = arg_value(cmd.raw_args(), "-cp").unwrap_or_default();
    let entries: Vec<&str> = cp.split(':').collect();
    assert!(entries.iter().any(|e| e.ends_with("1.21.1.jar")), "cp={cp}");
    assert!(
        entries
            .iter()
            .any(|e| e.contains("fabric-loader-0.16.10.jar"))
    );
    assert!(entries.iter().any(|e| e.contains("brigadier-1.3.10.jar")));
    Ok(())
}
