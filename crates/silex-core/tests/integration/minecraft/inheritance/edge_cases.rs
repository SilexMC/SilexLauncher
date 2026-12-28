//! `version.json` `inheritsFrom` 深度边界、旧版 natives 分离与规整化规则覆盖回归测试。

use silex_core::error::{CoreError, Result};
use silex_core::minecraft::{
    MAX_INHERITANCE_DEPTH, VersionMetadata, merge_version_metadata, resolve_version_with_loader,
};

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

    // Windows 保留设备名与尾部点号也必须以 InvalidMetadata 拒绝。
    for bad_id in ["CON", "NUL.txt", "1.21.4."] {
        let meta = VersionMetadata::from_json_str(&format!(
            r#"{{"id":"ok","inheritsFrom":"{bad_id}","mainClass":"m"}}"#
        ))?;
        let bad_err = resolve_version_with_loader(&meta, |_| Ok(meta.clone()));
        assert!(
            matches!(bad_err, Err(CoreError::InvalidMetadata { .. })),
            "expected InvalidMetadata for inherited id '{bad_id}', got {bad_err:?}"
        );
    }
    Ok(())
}

#[test]
fn enforces_exact_max_inheritance_depth_boundary() -> Result<()> {
    let make_chain_node = |idx: usize, total: usize| VersionMetadata {
        id: format!("v{idx}"),
        inherits_from: (idx + 1 < total).then(|| format!("v{}", idx + 1)),
        jar: None,
        version_type: None,
        main_class: "net.minecraft.client.main.Main".to_owned(),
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
    };

    // 正好 MAX_INHERITANCE_DEPTH（8）个版本（root + 7 父级）必须允许。
    let ok_root = make_chain_node(0, MAX_INHERITANCE_DEPTH);
    let ok_merged = resolve_version_with_loader(&ok_root, |id| {
        let idx = id.trim_start_matches('v').parse::<usize>().unwrap_or(0);
        Ok(make_chain_node(idx, MAX_INHERITANCE_DEPTH))
    })?;
    assert_eq!(ok_merged.id, "v0");

    // MAX_INHERITANCE_DEPTH + 1（9）个版本（root + 8 父级）必须拒绝。
    let fail_root = make_chain_node(0, MAX_INHERITANCE_DEPTH + 1);
    let fail_res = resolve_version_with_loader(&fail_root, |id| {
        let idx = id.trim_start_matches('v').parse::<usize>().unwrap_or(0);
        Ok(make_chain_node(idx, MAX_INHERITANCE_DEPTH + 1))
    });
    assert!(matches!(fail_res, Err(CoreError::InvalidMetadata { .. })));
    Ok(())
}

#[test]
fn merge_libraries_separates_legacy_natives_and_canonicalizes_rules() -> Result<()> {
    let parent = VersionMetadata::from_json_str(
        r#"{
            "id": "parent",
            "mainClass": "m",
            "libraries": [
                {
                    "name": "org.lwjgl.lwjgl:lwjgl-platform:2.9.4",
                    "natives": { "windows": "natives-windows-${arch}" }
                },
                {
                    "name": "com.example:lib:1.0",
                    "rules": [
                        { "action": "disallow", "os": { "name": "linux" } },
                        { "action": "allow", "os": { "name": "osx", "arch": "x86_64" } }
                    ]
                },
                {
                    "name": "com.example:empty-os:1.0",
                    "rules": [
                        { "action": "allow", "os": {} }
                    ]
                }
            ]
        }"#,
    )?;
    let child = VersionMetadata::from_json_str(
        r#"{
            "id": "child",
            "inheritsFrom": "parent",
            "mainClass": "m",
            "libraries": [
                {
                    "name": "org.lwjgl.lwjgl:lwjgl-platform:2.9.5"
                },
                {
                    "name": "com.example:lib:2.0",
                    "rules": [
                        { "action": "allow", "os": { "name": "macos", "arch": "x64" } },
                        { "action": "disallow", "os": { "name": "linux" } }
                    ]
                },
                {
                    "name": "com.example:empty-os:2.0",
                    "rules": [
                        { "action": "allow" }
                    ]
                }
            ]
        }"#,
    )?;

    let merged = merge_version_metadata(&parent, &child)?;
    let names: Vec<&str> = merged.libraries.iter().map(|l| l.name.as_str()).collect();
    // 同 group:artifact 的普通 Classpath 子库不应覆盖父级旧版 natives 条目。
    assert!(names.contains(&"org.lwjgl.lwjgl:lwjgl-platform:2.9.5"));
    assert!(names.contains(&"org.lwjgl.lwjgl:lwjgl-platform:2.9.4"));
    // 规整化规则（macos/x64 与 osx/x86_64 且顺序不同）应正确覆盖。
    assert!(names.contains(&"com.example:lib:2.0"));
    assert!(!names.contains(&"com.example:lib:1.0"));
    // 空 os {} 与缺失 os 规整后等价，应正确覆盖。
    assert!(names.contains(&"com.example:empty-os:2.0"));
    assert!(!names.contains(&"com.example:empty-os:1.0"));
    Ok(())
}
