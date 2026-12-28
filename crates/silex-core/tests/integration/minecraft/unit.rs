//! `minecraft/{assets,manifest,rules}` 单元测试（与生产代码物理分离）。

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use silex_core::error::{CoreError, Result};
use silex_core::minecraft::{
    AssetIndex, OsArch, OsName, Rule, RuleAction, RuleContext, RuleOs, VersionManifest,
    VersionType, asset_index_file_path, asset_object_official_url, evaluate_rules,
};
use silex_core::net::{
    DefaultMirrorProvider, ExpectedHash, MirrorPolicy, MirrorProvider, ResourceKind,
};
use uuid::Uuid;

const SAMPLE_ASSET_INDEX_JSON: &str = r#"{
    "virtual": true,
    "map_to_resources": true,
    "objects": {
        "icons/icon_16x16.png": {
            "hash": "BDF48EF6B5D0D23BBB02E17D04865216179F510A",
            "size": 3665
        },
        "minecraft/lang/zh_cn.json": {
            "hash": "ab1234567890abcdef1234567890abcdef123456",
            "size": 1024
        },
        "minecraft/lang/zh_cn_dup.json": {
            "hash": "ab1234567890abcdef1234567890abcdef123456",
            "size": 1024
        }
    }
}"#;

const SAMPLE_MANIFEST_JSON: &str = r#"{
    "latest": {
        "release": "1.21.4",
        "snapshot": "25w02a"
    },
    "versions": [
        {
            "id": "25w02a",
            "type": "snapshot",
            "url": "https://piston-meta.mojang.com/v1/packages/snap/25w02a.json",
            "time": "2025-01-08T13:00:00+00:00",
            "releaseTime": "2025-01-08T12:00:00+00:00",
            "sha1": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "complianceLevel": 1
        },
        {
            "id": "1.21.4",
            "type": "release",
            "url": "https://piston-meta.mojang.com/v1/packages/rel/1.21.4.json",
            "time": "2024-12-03T10:12:57+00:00",
            "releaseTime": "2024-12-03T10:12:57+00:00",
            "sha1": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "complianceLevel": 1
        },
        {
            "id": "b1.7.3",
            "type": "old_beta",
            "url": "https://piston-meta.mojang.com/v1/packages/beta/b1.7.3.json",
            "time": "2022-03-10T10:00:00+00:00",
            "releaseTime": "2011-07-08T00:00:00+00:00"
        },
        {
            "id": "a1.2.6",
            "type": "old_alpha",
            "url": "https://piston-meta.mojang.com/v1/packages/alpha/a1.2.6.json",
            "time": "2022-03-10T10:00:00+00:00",
            "releaseTime": "2010-12-03T00:00:00+00:00"
        },
        {
            "id": "future-1",
            "type": "experimental",
            "url": "https://piston-meta.mojang.com/v1/packages/exp/future-1.json",
            "time": "2026-01-01T00:00:00+00:00",
            "releaseTime": "2026-01-01T00:00:00+00:00"
        }
    ]
}"#;

#[test]
fn parses_asset_index_flags_and_deduplicates_download_tasks() -> Result<()> {
    let index = AssetIndex::from_json_str(SAMPLE_ASSET_INDEX_JSON)?;
    assert!(index.is_virtual);
    assert!(index.map_to_resources);
    assert_eq!(index.object_count(), 3);
    assert_eq!(index.total_size(), 3665 + 1024 + 1024);

    let assets_root = Path::new("mc").join("assets");
    let resolved = index.resolve_objects(&assets_root)?;
    assert_eq!(resolved.len(), 3);
    assert_eq!(
        resolved[0].relative_path,
        "objects/bd/bdf48ef6b5d0d23bbb02e17d04865216179f510a"
    );
    assert_eq!(
        resolved[0].local_path,
        assets_root
            .join("objects")
            .join("bd")
            .join("bdf48ef6b5d0d23bbb02e17d04865216179f510a")
    );
    assert_eq!(
        resolved[0].official_url,
        "https://resources.download.minecraft.net/bd/bdf48ef6b5d0d23bbb02e17d04865216179f510a"
    );

    let tasks = index.build_download_tasks(&assets_root)?;
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0].kind, ResourceKind::AssetObject);
    assert_eq!(tasks[0].expected_size, Some(3665));
    assert_eq!(
        tasks[0].expected_hash,
        Some(ExpectedHash::sha1(
            "bdf48ef6b5d0d23bbb02e17d04865216179f510a"
        ))
    );
    assert_eq!(tasks[1].expected_size, Some(1024));
    assert_eq!(
        tasks[1].expected_hash,
        Some(ExpectedHash::sha1(
            "ab1234567890abcdef1234567890abcdef123456"
        ))
    );
    Ok(())
}

#[test]
fn combines_asset_object_urls_with_bmclapi_mirror_rewrite() -> Result<()> {
    let hash = "ab1234567890abcdef1234567890abcdef123456";
    let official_url = asset_object_official_url(hash)?;
    assert_eq!(
        official_url,
        "https://resources.download.minecraft.net/ab/ab1234567890abcdef1234567890abcdef123456"
    );

    let provider = DefaultMirrorProvider::new(MirrorPolicy::Auto);
    let candidates = provider.resolve_candidates(ResourceKind::AssetObject, &official_url)?;
    assert_eq!(
        candidates,
        vec![
            "https://bmclapi2.bangbang93.com/assets/ab/ab1234567890abcdef1234567890abcdef123456",
            "https://resources.download.minecraft.net/ab/ab1234567890abcdef1234567890abcdef123456",
        ]
    );
    Ok(())
}

#[test]
fn rejects_invalid_hashes_and_unsafe_index_ids() {
    assert!(matches!(
        asset_object_official_url("short"),
        Err(CoreError::InvalidMetadata { .. })
    ));
    assert!(matches!(
        asset_object_official_url("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"),
        Err(CoreError::InvalidMetadata { .. })
    ));
    assert!(matches!(
        asset_index_file_path(Path::new("assets"), "../evil"),
        Err(CoreError::InvalidMetadata { .. })
    ));
}

#[test]
fn parses_manifest_and_filters_by_version_type() -> Result<()> {
    let manifest = VersionManifest::from_json_str(SAMPLE_MANIFEST_JSON)?;
    assert_eq!(manifest.latest.release, "1.21.4");
    assert_eq!(manifest.latest.snapshot, "25w02a");
    assert_eq!(manifest.versions.len(), 5);

    let releases = manifest.filter_by_type(VersionType::Release);
    assert_eq!(releases.len(), 1);
    assert_eq!(releases[0].id, "1.21.4");
    assert_eq!(
        releases[0].sha1.as_deref(),
        Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
    );

    let olds = manifest.filter_by_types(&[VersionType::OldBeta, VersionType::OldAlpha]);
    let old_ids: Vec<&str> = olds.iter().map(|entry| entry.id.as_str()).collect();
    assert_eq!(old_ids, vec!["b1.7.3", "a1.2.6"]);
    assert_eq!(olds[0].sha1, None);

    let unknown = manifest.find_version("future-1");
    assert!(unknown.is_some());
    if let Some(entry) = unknown {
        assert_eq!(entry.version_type, VersionType::Unknown);
    }
    Ok(())
}

#[test]
fn saves_and_loads_manifest_cache_atomically() -> Result<()> {
    let manifest = VersionManifest::from_json_str(SAMPLE_MANIFEST_JSON)?;
    let dir = std::env::temp_dir().join(format!("silex-manifest-cache-{}", Uuid::new_v4()));
    let cache_file = dir.join("cache").join("version_manifest_v2.json");

    manifest.save_to_file(&cache_file)?;
    let reloaded = VersionManifest::load_from_file(&cache_file)?;
    assert_eq!(reloaded, manifest);

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn empty_rules_allow_by_default() {
    let ctx = RuleContext::for_platform(OsName::Windows, OsArch::X64);
    assert!(evaluate_rules(&[], &ctx));
}

#[test]
fn allow_all_then_disallow_osx_works_across_platforms() {
    let rules = vec![
        Rule {
            action: RuleAction::Allow,
            os: None,
            features: BTreeMap::new(),
        },
        Rule {
            action: RuleAction::Disallow,
            os: Some(RuleOs {
                name: Some("osx".to_owned()),
                version: None,
                arch: None,
            }),
            features: BTreeMap::new(),
        },
    ];

    assert!(evaluate_rules(
        &rules,
        &RuleContext::for_platform(OsName::Windows, OsArch::X64)
    ));
    assert!(evaluate_rules(
        &rules,
        &RuleContext::for_platform(OsName::Linux, OsArch::X64)
    ));
    assert!(!evaluate_rules(
        &rules,
        &RuleContext::for_platform(OsName::Osx, OsArch::Arm64)
    ));
}

#[test]
fn matches_arch_os_version_and_features() {
    let win10_rule = vec![Rule {
        action: RuleAction::Allow,
        os: Some(RuleOs {
            name: Some("windows".to_owned()),
            version: Some(r"^10\.".to_owned()),
            arch: Some("x64".to_owned()),
        }),
        features: BTreeMap::new(),
    }];

    let win10_x64 =
        RuleContext::for_platform(OsName::Windows, OsArch::X64).with_os_version("10.0.22631");
    let win10_arm =
        RuleContext::for_platform(OsName::Windows, OsArch::Arm64).with_os_version("10.0.22631");
    let win_no_ver = RuleContext::for_platform(OsName::Windows, OsArch::X64);

    assert!(evaluate_rules(&win10_rule, &win10_x64));
    assert!(!evaluate_rules(&win10_rule, &win10_arm));
    assert!(!evaluate_rules(&win10_rule, &win_no_ver));

    let mut features = BTreeMap::new();
    features.insert("has_custom_resolution".to_owned(), true);
    let feature_rule = vec![Rule {
        action: RuleAction::Allow,
        os: None,
        features,
    }];
    assert!(!evaluate_rules(&feature_rule, &win10_x64));
    assert!(evaluate_rules(
        &feature_rule,
        &win10_x64.with_feature("has_custom_resolution", true)
    ));
}
