//! 实例页「内容」与「世界」标签辅助纯函数单元测试。

use gpui_kit::ImageFormat;
use silex_content::store::{
    BlobHashes, IndexedBlob, InstanceResourceRef, InstanceResourceView, LinkMode, ResourceKind,
    ResourceMetadata,
};
use silex_core::instance::{WorldDifficulty, WorldGameMode};

use crate::state::instances::resources::ResourceFilterKind;
use crate::state::instances::resources::helpers::{
    count_by_filter, detect_image_format, format_authors_summary, infer_import_kind,
    resource_display_name, resource_file_name, reusable_global_blobs, suggest_blob_filename,
};
use crate::state::instances::worlds::{
    format_last_played_relative, format_unix_date_utc, world_difficulty_i18n_key,
    world_game_mode_i18n_key,
};

fn sample_blob(
    sha256: &str,
    kind: ResourceKind,
    id: Option<&str>,
    name: &str,
    version: Option<&str>,
    authors: &[&str],
) -> IndexedBlob {
    IndexedBlob {
        hashes: BlobHashes {
            sha1: "a".repeat(40),
            sha256: sha256.to_owned(),
            sha512: "c".repeat(128),
            size: 1024,
        },
        metadata: ResourceMetadata {
            kind,
            id: id.map(str::to_owned),
            name: name.to_owned(),
            version: version.map(str::to_owned),
            description: None,
            authors: authors.iter().map(|s| (*s).to_owned()).collect(),
            loader: None,
            icon_path: None,
            pack_format: None,
        },
        modrinth_project_id: None,
        modrinth_version_id: None,
        created_at: 0,
        updated_at: 0,
    }
}

fn sample_view(rel: &str, kind: ResourceKind, blob: Option<IndexedBlob>) -> InstanceResourceView {
    InstanceResourceView {
        reference: InstanceResourceRef {
            instance_id: "inst-1".to_owned(),
            relative_path: rel.to_owned(),
            blob_sha256: blob
                .as_ref()
                .map(|b| b.hashes.sha256.clone())
                .unwrap_or_else(|| "0".repeat(64)),
            kind,
            enabled: !rel.ends_with(".disabled"),
            link_mode: LinkMode::HardLink,
            updated_at: 0,
        },
        blob,
    }
}

#[test]
fn detects_image_format_by_magic_and_extension() {
    assert_eq!(
        detect_image_format("icon.bin", b"\x89PNG\r\n\x1a\nxxxx"),
        Some(ImageFormat::Png)
    );
    assert_eq!(
        detect_image_format("icon.bin", &[0xFF, 0xD8, 0xFF, 0xE0]),
        Some(ImageFormat::Jpeg)
    );
    assert_eq!(
        detect_image_format("icon.bin", b"RIFF\x10\x00\x00\x00WEBPxxxx"),
        Some(ImageFormat::Webp)
    );
    assert_eq!(
        detect_image_format("icon.bin", b"GIF89a\x00\x00"),
        Some(ImageFormat::Gif)
    );
    assert_eq!(
        detect_image_format("assets/demo/logo.JPEG", b"fallback"),
        Some(ImageFormat::Jpeg)
    );
    assert_eq!(
        detect_image_format("assets/demo/pack.png", b"fallback"),
        Some(ImageFormat::Png)
    );
    assert_eq!(detect_image_format("assets/demo/readme.txt", b"text"), None);
}

#[test]
fn infers_import_kind_from_detected_filter_and_extension() {
    assert_eq!(
        infer_import_kind(ResourceKind::ShaderPack, "foo.jar", ResourceFilterKind::Mod),
        ResourceKind::ShaderPack
    );
    assert_eq!(
        infer_import_kind(
            ResourceKind::Unknown,
            "foo.zip",
            ResourceFilterKind::ShaderPack
        ),
        ResourceKind::ShaderPack
    );
    assert_eq!(
        infer_import_kind(ResourceKind::Unknown, "foo.jar", ResourceFilterKind::All),
        ResourceKind::Mod
    );
    assert_eq!(
        infer_import_kind(ResourceKind::Unknown, "pack.zip", ResourceFilterKind::All),
        ResourceKind::ResourcePack
    );
}

#[test]
fn suggests_safe_blob_filenames() {
    let normal = sample_blob(
        "abcdef0123456789",
        ResourceKind::Mod,
        Some("sodium"),
        "Sodium",
        Some("0.6.0+mc1.21"),
        &[],
    );
    assert_eq!(suggest_blob_filename(&normal), "sodium-0.6.0-mc1.21.jar");

    let traversal = sample_blob(
        "abcdef0123456789",
        ResourceKind::ResourcePack,
        Some("../bad:name/pack"),
        "Bad Pack",
        None,
        &[],
    );
    let sanitized = suggest_blob_filename(&traversal);
    assert!(sanitized.ends_with(".zip"));
    assert!(!sanitized.contains('/'));
    assert!(!sanitized.contains(':'));
    assert!(!sanitized.contains(".."));

    let empty = sample_blob(
        "1234567890abcdef1234",
        ResourceKind::ShaderPack,
        Some(""),
        "   ",
        None,
        &[],
    );
    assert_eq!(suggest_blob_filename(&empty), "1234567890ab.zip");
}

#[test]
fn filters_reusable_global_blobs_and_formats_metadata() {
    let blobs = vec![
        sample_blob(
            "aaaa1111",
            ResourceKind::Mod,
            Some("sodium"),
            "Sodium",
            Some("0.6"),
            &["jellysquid3", "IMS", "third"],
        ),
        sample_blob(
            "bbbb2222",
            ResourceKind::DataPack,
            Some("terralith"),
            "Terralith",
            None,
            &[],
        ),
        sample_blob(
            "cccc3333",
            ResourceKind::ShaderPack,
            None,
            "Complementary",
            None,
            &["EminGT"],
        ),
        sample_blob("dddd4444", ResourceKind::Unknown, None, "Broken", None, &[]),
    ];

    let all = reusable_global_blobs(&blobs, ResourceFilterKind::All, "");
    assert_eq!(all.len(), 2);

    let by_author = reusable_global_blobs(&blobs, ResourceFilterKind::All, "eming");
    assert_eq!(by_author.len(), 1);
    assert_eq!(by_author[0].metadata.name, "Complementary");

    let by_hash = reusable_global_blobs(&blobs, ResourceFilterKind::Mod, "aaaa");
    assert_eq!(by_hash.len(), 1);
    assert_eq!(by_hash[0].metadata.name, "Sodium");

    assert_eq!(
        format_authors_summary(&blobs[0].metadata.authors).as_deref(),
        Some("jellysquid3, IMS +1")
    );
    assert_eq!(format_authors_summary(&[]), None);

    let views = vec![
        sample_view("mods/sodium.jar", ResourceKind::Mod, Some(blobs[0].clone())),
        sample_view(
            "resourcepacks/faithful.zip.disabled",
            ResourceKind::ResourcePack,
            None,
        ),
    ];
    assert_eq!(resource_file_name("mods/sodium.jar"), "sodium.jar");
    assert_eq!(resource_display_name(&views[0]), "Sodium");
    assert_eq!(resource_display_name(&views[1]), "faithful.zip");
    assert_eq!(count_by_filter(&views, ResourceFilterKind::All), 2);
    assert_eq!(count_by_filter(&views, ResourceFilterKind::Mod), 1);
    assert_eq!(count_by_filter(&views, ResourceFilterKind::ShaderPack), 0);
}

#[test]
fn maps_world_modes_difficulties_and_dates() {
    assert_eq!(
        world_game_mode_i18n_key(WorldGameMode::Survival),
        "versions.world_mode_survival"
    );
    assert_eq!(
        world_game_mode_i18n_key(WorldGameMode::Creative),
        "versions.world_mode_creative"
    );
    assert_eq!(
        world_game_mode_i18n_key(WorldGameMode::Adventure),
        "versions.world_mode_adventure"
    );
    assert_eq!(
        world_game_mode_i18n_key(WorldGameMode::Spectator),
        "versions.world_mode_spectator"
    );
    assert_eq!(
        world_game_mode_i18n_key(WorldGameMode::Unknown(99)),
        "versions.singleplayer"
    );

    assert_eq!(
        world_difficulty_i18n_key(WorldDifficulty::Hard),
        Some("versions.world_diff_hard")
    );
    assert_eq!(world_difficulty_i18n_key(WorldDifficulty::Unknown(9)), None);

    assert_eq!(format_unix_date_utc(0), "1970-01-01");
    assert_eq!(format_unix_date_utc(1_709_164_800), "2024-02-29");
    assert_eq!(format_unix_date_utc(1_798_243_200), "2026-12-26");

    let now_ms = 1_798_243_200_000;
    assert_eq!(format_last_played_relative(None, now_ms), None);
    assert_eq!(format_last_played_relative(Some(0), now_ms), None);
    assert!(format_last_played_relative(Some(now_ms - 10_000), now_ms).is_some());
    assert!(format_last_played_relative(Some(now_ms - 5 * 60_000), now_ms).is_some());
    assert!(format_last_played_relative(Some(now_ms - 3 * 3_600_000), now_ms).is_some());
    assert!(format_last_played_relative(Some(now_ms - 2 * 86_400_000), now_ms).is_some());
    let older = format_last_played_relative(Some(now_ms - 10 * 86_400_000), now_ms);
    assert!(older.as_deref().is_some_and(|s| s.contains("2026-12-16")));
}
