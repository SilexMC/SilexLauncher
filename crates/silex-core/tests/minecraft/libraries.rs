//! 依赖库 Maven 坐标解析、跨平台 natives 筛选与缺失校验字段容错测试。

use std::path::Path;

use silex_core::error::{CoreError, Result};
use silex_core::minecraft::{
    LibraryKind, MavenCoordinate, OsArch, OsName, RuleContext, VersionMetadata,
    extract_library_download_tasks, resolve_libraries,
};
use silex_core::net::{ExpectedHash, ResourceKind};

const MIXED_LIBRARIES_JSON: &str = r#"{
    "id": "test-mixed",
    "mainClass": "net.minecraft.client.main.Main",
    "libraries": [
        {
            "name": "com.mojang:brigadier:1.0.18",
            "downloads": {
                "artifact": {
                    "path": "com/mojang/brigadier/1.0.18/brigadier-1.0.18.jar",
                    "sha1": "c1ef1234282716483c92183f49bef47b1a89ffa9",
                    "size": 77160,
                    "url": "https://libraries.minecraft.net/com/mojang/brigadier/1.0.18/brigadier-1.0.18.jar"
                }
            }
        },
        {
            "name": "org.lwjgl.lwjgl:lwjgl-platform:2.9.4-nightly-20150209",
            "downloads": {
                "artifact": {
                    "path": "org/lwjgl/lwjgl/lwjgl-platform/2.9.4-nightly-20150209/lwjgl-platform-2.9.4-nightly-20150209.jar",
                    "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl/lwjgl-platform/2.9.4-nightly-20150209/lwjgl-platform-2.9.4-nightly-20150209.jar"
                },
                "classifiers": {
                    "natives-windows-64": {
                        "path": "org/lwjgl/lwjgl/lwjgl-platform/2.9.4-nightly-20150209/lwjgl-platform-2.9.4-nightly-20150209-natives-windows-64.jar",
                        "sha1": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                        "size": 613748,
                        "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl/lwjgl-platform/2.9.4-nightly-20150209/lwjgl-platform-2.9.4-nightly-20150209-natives-windows-64.jar"
                    },
                    "natives-windows-32": {
                        "path": "org/lwjgl/lwjgl/lwjgl-platform/2.9.4-nightly-20150209/lwjgl-platform-2.9.4-nightly-20150209-natives-windows-32.jar",
                        "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl/lwjgl-platform/2.9.4-nightly-20150209/lwjgl-platform-2.9.4-nightly-20150209-natives-windows-32.jar"
                    },
                    "natives-osx": {
                        "path": "org/lwjgl/lwjgl/lwjgl-platform/2.9.4-nightly-20150209/lwjgl-platform-2.9.4-nightly-20150209-natives-osx.jar",
                        "sha1": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                        "size": 520000,
                        "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl/lwjgl-platform/2.9.4-nightly-20150209/lwjgl-platform-2.9.4-nightly-20150209-natives-osx.jar"
                    },
                    "natives-linux": {
                        "path": "org/lwjgl/lwjgl/lwjgl-platform/2.9.4-nightly-20150209/lwjgl-platform-2.9.4-nightly-20150209-natives-linux.jar",
                        "sha1": "cccccccccccccccccccccccccccccccccccccccc",
                        "size": 510000,
                        "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl/lwjgl-platform/2.9.4-nightly-20150209/lwjgl-platform-2.9.4-nightly-20150209-natives-linux.jar"
                    }
                }
            },
            "natives": {
                "windows": "natives-windows-${arch}",
                "osx": "natives-osx",
                "linux": "natives-linux"
            },
            "extract": {
                "exclude": ["META-INF/"]
            }
        },
        {
            "name": "org.lwjgl:lwjgl:3.3.3:natives-windows-arm64",
            "downloads": {
                "artifact": {
                    "path": "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows-arm64.jar",
                    "sha1": "dddddddddddddddddddddddddddddddddddddddd",
                    "size": 99999,
                    "url": "https://libraries.minecraft.net/org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows-arm64.jar"
                }
            },
            "rules": [
                { "action": "allow", "os": { "name": "windows", "arch": "arm64" } }
            ]
        },
        {
            "name": "net.fabricmc:tiny-mappings-parser:0.3.0",
            "url": "https://maven.fabricmc.net/"
        }
    ]
}"#;

#[test]
fn parses_maven_coordinates_and_rejects_invalid_inputs() -> Result<()> {
    let simple = MavenCoordinate::parse("com.mojang:brigadier:1.0.18")?;
    assert_eq!(
        simple.relative_path(),
        "com/mojang/brigadier/1.0.18/brigadier-1.0.18.jar"
    );
    assert!(!simple.is_native_classifier());

    let native = MavenCoordinate::parse("org.lwjgl:lwjgl:3.3.3:natives-windows-arm64")?;
    assert_eq!(
        native.relative_path(),
        "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows-arm64.jar"
    );
    assert!(native.is_native_classifier());

    let custom_ext = MavenCoordinate::parse("net.example:tool:1.0:bin@zip")?;
    assert_eq!(
        custom_ext.relative_path(),
        "net/example/tool/1.0/tool-1.0-bin.zip"
    );

    assert!(matches!(
        MavenCoordinate::parse("invalid:only-two"),
        Err(CoreError::InvalidMetadata { .. })
    ));
    assert!(matches!(
        MavenCoordinate::parse("com.evil:..:1.0"),
        Err(CoreError::InvalidMetadata { .. })
    ));
    Ok(())
}

#[test]
fn resolves_libraries_across_windows_x64_x86_arm64_macos_and_linux() -> Result<()> {
    let meta = VersionMetadata::from_json_str(MIXED_LIBRARIES_JSON)?;
    let root = Path::new("/mc/libraries");

    // Windows x64：主库 + 旧版 artifact + natives-windows-64 + 自定义仓库库（不含 arm64 库）。
    let win_x64 = resolve_libraries(
        &meta.libraries,
        &RuleContext::for_platform(OsName::Windows, OsArch::X64),
        root,
    )?;
    let win_x64_paths: Vec<&str> = win_x64.iter().map(|i| i.relative_path.as_str()).collect();
    assert_eq!(
        win_x64_paths,
        vec![
            "com/mojang/brigadier/1.0.18/brigadier-1.0.18.jar",
            "org/lwjgl/lwjgl/lwjgl-platform/2.9.4-nightly-20150209/lwjgl-platform-2.9.4-nightly-20150209.jar",
            "org/lwjgl/lwjgl/lwjgl-platform/2.9.4-nightly-20150209/lwjgl-platform-2.9.4-nightly-20150209-natives-windows-64.jar",
            "net/fabricmc/tiny-mappings-parser/0.3.0/tiny-mappings-parser-0.3.0.jar",
        ]
    );
    assert_eq!(win_x64[1].kind, LibraryKind::Classpath);
    assert!(win_x64[1].on_classpath);
    assert_eq!(win_x64[2].kind, LibraryKind::Native);
    assert!(!win_x64[2].on_classpath);
    assert_eq!(win_x64[2].extract_exclude, vec!["META-INF/"]);

    // 校验缺失 sha1/size 的容错策略：brigadier 有校验，lwjgl-platform 主工件无校验，Fabric 库按自定义基址推算 URL。
    let tasks = extract_library_download_tasks(&win_x64);
    assert_eq!(tasks.len(), 4);
    assert_eq!(tasks[0].kind, ResourceKind::Library);
    assert_eq!(tasks[0].expected_size, Some(77160));
    assert_eq!(
        tasks[0].expected_hash,
        Some(ExpectedHash::sha1(
            "c1ef1234282716483c92183f49bef47b1a89ffa9"
        ))
    );
    assert_eq!(tasks[1].expected_size, None);
    assert_eq!(tasks[1].expected_hash, None);
    assert_eq!(
        tasks[3].official_url,
        "https://maven.fabricmc.net/net/fabricmc/tiny-mappings-parser/0.3.0/tiny-mappings-parser-0.3.0.jar"
    );

    // Windows x86：应解析出 natives-windows-32 且允许缺失 sha1/size。
    let win_x86 = resolve_libraries(
        &meta.libraries,
        &RuleContext::for_platform(OsName::Windows, OsArch::X86),
        root,
    )?;
    let native_x86 = win_x86.iter().find(|i| i.kind == LibraryKind::Native);
    assert!(native_x86.is_some());
    if let Some(item) = native_x86 {
        assert!(item.relative_path.ends_with("natives-windows-32.jar"));
        assert!(
            item.download_task
                .as_ref()
                .is_some_and(|t| t.expected_hash.is_none() && t.expected_size.is_none())
        );
    }

    // Windows arm64：应命中新版独立 natives-windows-arm64 库，且必须保留在 Classpath 上。
    let win_arm64 = resolve_libraries(
        &meta.libraries,
        &RuleContext::for_platform(OsName::Windows, OsArch::Arm64),
        root,
    )?;
    assert!(win_arm64.iter().any(|i| i.kind == LibraryKind::Native
        && i.on_classpath
        && i.relative_path.ends_with("natives-windows-arm64.jar")));

    // macOS 与 Linux：各自仅命中对应平台 natives。
    let osx = resolve_libraries(
        &meta.libraries,
        &RuleContext::for_platform(OsName::Osx, OsArch::Arm64),
        root,
    )?;
    assert!(
        osx.iter()
            .any(|i| i.kind == LibraryKind::Native && i.relative_path.ends_with("natives-osx.jar"))
    );

    let linux = resolve_libraries(
        &meta.libraries,
        &RuleContext::for_platform(OsName::Linux, OsArch::X64),
        root,
    )?;
    assert!(
        linux.iter().any(
            |i| i.kind == LibraryKind::Native && i.relative_path.ends_with("natives-linux.jar")
        )
    );
    Ok(())
}

#[test]
fn rejects_path_traversal_in_artifact_path_and_native_classifier() -> Result<()> {
    let ctx = RuleContext::for_platform(OsName::Windows, OsArch::X64);
    let root = Path::new("/mc/libraries");

    let evil_artifact_path = r#"{
        "id": "evil-1",
        "mainClass": "net.minecraft.client.main.Main",
        "libraries": [
            {
                "name": "com.example:safe:1.0",
                "downloads": {
                    "artifact": {
                        "path": "../../evil.jar",
                        "url": "https://libraries.minecraft.net/evil.jar"
                    }
                }
            }
        ]
    }"#;
    let meta1 = VersionMetadata::from_json_str(evil_artifact_path)?;
    assert!(matches!(
        resolve_libraries(&meta1.libraries, &ctx, root),
        Err(CoreError::InvalidMetadata { .. })
    ));

    let evil_drive_path = r#"{
        "id": "evil-2",
        "mainClass": "net.minecraft.client.main.Main",
        "libraries": [
            {
                "name": "com.example:safe:1.0",
                "downloads": {
                    "artifact": {
                        "path": "C:/Windows/System32/evil.dll",
                        "url": "https://libraries.minecraft.net/evil.dll"
                    }
                }
            }
        ]
    }"#;
    let meta2 = VersionMetadata::from_json_str(evil_drive_path)?;
    assert!(matches!(
        resolve_libraries(&meta2.libraries, &ctx, root),
        Err(CoreError::InvalidMetadata { .. })
    ));

    let evil_native_classifier = r#"{
        "id": "evil-3",
        "mainClass": "net.minecraft.client.main.Main",
        "libraries": [
            {
                "name": "org.lwjgl:lwjgl:2.9.4",
                "natives": {
                    "windows": "../evil-native"
                }
            }
        ]
    }"#;
    let meta3 = VersionMetadata::from_json_str(evil_native_classifier)?;
    assert!(matches!(
        resolve_libraries(&meta3.libraries, &ctx, root),
        Err(CoreError::InvalidMetadata { .. })
    ));
    Ok(())
}
