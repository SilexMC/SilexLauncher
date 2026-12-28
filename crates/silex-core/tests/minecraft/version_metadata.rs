//! 单版本元数据（1.8.9 老格式与 1.21.4 新格式）解析与 `rules` 规则引擎测试。

use silex_core::error::Result;
use silex_core::minecraft::{
    OsArch, OsName, Rule, RuleAction, RuleContext, RuleOs, VersionMetadata, VersionType,
    evaluate_rules, format_minecraft_lang_code, version_supports_quick_play,
    version_uses_legacy_lang_code,
};

/// 脱敏精简版 1.8.9 元数据夹具（老版 `minecraftArguments`、缺失 `javaVersion`、旧版 `natives` 映射与缺失可选 `sha1`/`size`）。
const FIXTURE_1_8_9: &str = r#"{
    "id": "1.8.9",
    "type": "release",
    "mainClass": "net.minecraft.client.main.Main",
    "minecraftArguments": "--username ${auth_player_name} --version ${version_name} --gameDir ${game_directory}",
    "assets": "1.8",
    "assetIndex": {
        "id": "1.8",
        "sha1": "f6ad102bcaa53b1a58358f16e376d548d44933ec",
        "size": 78494,
        "totalSize": 114885064,
        "url": "https://launchermeta.mojang.com/v1/packages/f6ad102bcaa53b1a58358f16e376d548d44933ec/1.8.json"
    },
    "downloads": {
        "client": {
            "sha1": "3870888a6c3d349d3771a3e9d16c9bf5e076b908",
            "size": 8461484,
            "url": "https://launcher.mojang.com/v1/objects/3870888a6c3d349d3771a3e9d16c9bf5e076b908/client.jar"
        }
    },
    "libraries": [
        {
            "name": "org.lwjgl.lwjgl:lwjgl:2.9.4-nightly-20150209",
            "downloads": {
                "artifact": {
                    "path": "org/lwjgl/lwjgl/lwjgl/2.9.4-nightly-20150209/lwjgl-2.9.4-nightly-20150209.jar",
                    "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl/lwjgl/2.9.4-nightly-20150209/lwjgl-2.9.4-nightly-20150209.jar"
                }
            },
            "rules": [
                { "action": "allow" },
                { "action": "disallow", "os": { "name": "osx" } }
            ]
        },
        {
            "name": "org.lwjgl.lwjgl:lwjgl-platform:2.9.4-nightly-20150209",
            "natives": {
                "linux": "natives-linux",
                "osx": "natives-osx",
                "windows": "natives-windows-${arch}"
            },
            "extract": {
                "exclude": ["META-INF/"]
            }
        }
    ]
}"#;

/// 脱敏精简版 1.21.4 元数据夹具（新版 `arguments.{jvm,game}`、`javaVersion: 21`、独立 `natives-windows` 库与 `features` 规则）。
const FIXTURE_1_21_4: &str = r#"{
    "id": "1.21.4",
    "type": "release",
    "mainClass": "net.minecraft.client.main.Main",
    "javaVersion": {
        "component": "java-runtime-delta",
        "majorVersion": 21
    },
    "arguments": {
        "game": [
            "--username",
            "${auth_player_name}",
            {
                "rules": [
                    { "action": "allow", "features": { "is_demo_user": true } }
                ],
                "value": "--demo"
            },
            {
                "rules": [
                    { "action": "allow", "features": { "has_custom_resolution": true } }
                ],
                "value": ["--width", "${resolution_width}", "--height", "${resolution_height}"]
            }
        ],
        "jvm": [
            {
                "rules": [
                    { "action": "allow", "os": { "name": "osx" } }
                ],
                "value": ["-XstartOnFirstThread"]
            },
            {
                "rules": [
                    { "action": "allow", "os": { "name": "windows" } }
                ],
                "value": "-XX:HeapDumpPath=MojangTricksIntelDriversForPerformance_javaw.exe_minecraft.exe.heapdump"
            },
            {
                "rules": [
                    { "action": "allow", "os": { "arch": "x86" } }
                ],
                "value": "-Xss1M"
            },
            "-Djava.library.path=${natives_directory}",
            "-cp",
            "${classpath}"
        ]
    },
    "libraries": [
        {
            "name": "org.lwjgl:lwjgl:3.3.3:natives-windows",
            "downloads": {
                "artifact": {
                    "path": "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar",
                    "sha1": "1111111111111111111111111111111111111111",
                    "size": 123456,
                    "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar"
                }
            },
            "rules": [
                { "action": "allow", "os": { "name": "windows" } }
            ]
        }
    ]
}"#;

#[test]
fn parses_legacy_1_8_9_metadata_with_optional_fields() -> Result<()> {
    let meta = VersionMetadata::from_json_str(FIXTURE_1_8_9)?;
    assert_eq!(meta.id, "1.8.9");
    assert_eq!(meta.version_type, Some(VersionType::Release));
    assert_eq!(meta.required_java_major_version(), 8);
    assert_eq!(meta.libraries.len(), 2);

    // 确认缺失 sha1 与 size 的依赖工件不会导致反序列化失败。
    let first_artifact = meta.libraries[0]
        .downloads
        .as_ref()
        .and_then(|d| d.artifact.as_ref());
    assert!(first_artifact.is_some());
    if let Some(artifact) = first_artifact {
        assert_eq!(artifact.sha1, None);
        assert_eq!(artifact.size, None);
    }

    let win_ctx = RuleContext::for_platform(OsName::Windows, OsArch::X64);
    let osx_ctx = RuleContext::for_platform(OsName::Osx, OsArch::Arm64);
    assert!(evaluate_rules(&meta.libraries[0].rules, &win_ctx));
    assert!(!evaluate_rules(&meta.libraries[0].rules, &osx_ctx));

    let game_args = meta.resolved_game_arguments(&win_ctx);
    assert_eq!(
        game_args,
        vec![
            "--username",
            "${auth_player_name}",
            "--version",
            "${version_name}",
            "--gameDir",
            "${game_directory}",
        ]
    );
    assert!(meta.resolved_jvm_arguments(&win_ctx).is_empty());
    Ok(())
}

#[test]
fn parses_modern_1_21_4_metadata_and_evaluates_jvm_and_game_rules() -> Result<()> {
    let meta = VersionMetadata::from_json_str(FIXTURE_1_21_4)?;
    assert_eq!(meta.id, "1.21.4");
    assert_eq!(meta.required_java_major_version(), 21);

    let win_x64 = RuleContext::for_platform(OsName::Windows, OsArch::X64)
        .with_feature("has_custom_resolution", true);
    let game_args = meta.resolved_game_arguments(&win_x64);
    assert_eq!(
        game_args,
        vec![
            "--username",
            "${auth_player_name}",
            "--width",
            "${resolution_width}",
            "--height",
            "${resolution_height}",
        ]
    );

    let win_jvm = meta.resolved_jvm_arguments(&win_x64);
    assert!(win_jvm.iter().any(|arg| arg.contains("HeapDumpPath")));
    assert!(!win_jvm.iter().any(|arg| arg == "-XstartOnFirstThread"));
    assert!(!win_jvm.iter().any(|arg| arg == "-Xss1M"));

    let osx_arm = RuleContext::for_platform(OsName::Osx, OsArch::Arm64);
    let osx_jvm = meta.resolved_jvm_arguments(&osx_arm);
    assert!(osx_jvm.iter().any(|arg| arg == "-XstartOnFirstThread"));
    assert!(!osx_jvm.iter().any(|arg| arg.contains("HeapDumpPath")));

    let win_x86 = RuleContext::for_platform(OsName::Windows, OsArch::X86);
    let x86_jvm = meta.resolved_jvm_arguments(&win_x86);
    assert!(x86_jvm.iter().any(|arg| arg == "-Xss1M"));
    Ok(())
}

#[test]
fn rule_context_current_does_not_panic_and_regex_engine_handles_all_operators() {
    let _current = RuleContext::current();

    let matches_version = |pattern: &str, version: &str| {
        let ctx = RuleContext::for_platform(OsName::Windows, OsArch::X64).with_os_version(version);
        let rule = Rule {
            action: RuleAction::Allow,
            os: Some(RuleOs {
                name: None,
                version: Some(pattern.to_owned()),
                arch: None,
            }),
            features: std::collections::BTreeMap::new(),
        };
        rule.matches(&ctx)
    };

    assert!(matches_version(r"^10\.0\.\d+$", "10.0.22631"));
    assert!(!matches_version(r"^10\.0\.\d+$", "10.0.22631a"));
    assert!(matches_version(r"^1[0-9]\.\d*\.?[0-9]+$", "14.2"));
    assert!(matches_version(r"^1[0-9]\.\d*\.?[0-9]+$", "14..2"));
    assert!(matches_version(r"^[^0-9]+$", "alpha"));
    assert!(!matches_version(r"^[^0-9]+$", "a1b"));
    assert!(matches_version(r"^(?:10|11)\.\d+\.\d+$", "11.0.2"));
    assert!(!matches_version(r"^(?:10|11)\.\d+\.\d+$", "12.0.2"));
    assert!(matches_version(r"^(win|mac)-v\w+\s*$", "win-v10_a "));

    // 抗 ReDoS：指数级回溯模式在线性时间内返回 false。
    assert!(!matches_version(r"^(a+)+b$", &"a".repeat(32)));

    // 畸形表达式安全返回 false，绝不 panic。
    for bad_pattern in [
        "(", "[0-9", "[]", "[9-0]", r"10\", "*", "+", "?", "a**", "a)", "(?x)abc",
    ] {
        assert!(
            !matches_version(bad_pattern, "10.0.22631"),
            "malformed pattern '{bad_pattern}' must return false"
        );
    }
}

#[test]
fn quick_play_parses_minor_prefix_before_rc_suffix() {
    assert!(version_supports_quick_play("1.20_rc1"));
    assert!(!version_supports_quick_play("1.19_rc1"));
    assert!(version_supports_quick_play("1.21.4"));
    assert!(version_supports_quick_play("23w14a"));
    assert!(!version_supports_quick_play("23w13a"));
}

#[test]
fn legacy_lang_code_casing_distinguishes_1_10_and_1_11() {
    for legacy in [
        "1.0",
        "1.2.5",
        "1.6.4",
        "1.7.10",
        "1.8.9",
        "1.9.4",
        "1.10",
        "1.10.2",
        "1.10.2-forge-12.18.3.2511",
        "1.8.9-OptiFine_HD_U_M5",
        "15w31a",
        "16w21b",
        "16w31a",
        "b1.7.3",
        "a1.2.6",
    ] {
        assert!(
            version_uses_legacy_lang_code(legacy),
            "expected legacy lang casing for '{legacy}'"
        );
        assert_eq!(format_minecraft_lang_code("zh_cn", legacy), "zh_CN");
        assert_eq!(format_minecraft_lang_code("en_us", legacy), "en_US");
        assert_eq!(format_minecraft_lang_code("pt_br", legacy), "pt_BR");
    }

    for modern in [
        "1.11",
        "1.11-pre1",
        "1.11.2",
        "1.12.2",
        "1.16.5",
        "1.20.1",
        "1.21.4",
        "26.1",
        "16w32a",
        "17w06a",
        "23w14a",
        "",
    ] {
        assert!(
            !version_uses_legacy_lang_code(modern),
            "expected modern lowercase lang casing for '{modern}'"
        );
        assert_eq!(format_minecraft_lang_code("zh_cn", modern), "zh_cn");
        assert_eq!(format_minecraft_lang_code("zh_CN", modern), "zh_cn");
        assert_eq!(format_minecraft_lang_code("en_US", modern), "en_us");
    }
}
