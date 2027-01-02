//! 实例管理、导入导出、资源筛选与单人世界展示纯逻辑集成测试。

use std::path::{Path, PathBuf};

use gpui_kit::ImageFormat;
use silex_app::test_support::features::instances::{
    InstanceConfigFormInput, ResourceFilterKind, ResourcesStoreState, build_export_filename,
    build_external_import_request, count_by_filter, detect_image_format, format_authors_summary,
    format_external_probe_summary, format_last_played_relative, format_play_time_minutes,
    format_unix_date_utc, infer_dir_display_name, infer_import_kind, loader_badge_label,
    parse_instance_config_form, resolve_instance_icon_path, resource_display_name,
    resource_file_name, reusable_global_blobs, suggest_blob_filename, validate_custom_icon_path,
    validate_duplicate_name, validate_rename_name, world_game_mode_i18n_key,
};
use silex_content::store::{
    BlobHashes, ExternalLayoutKind, ExternalVersionCandidate, IndexedBlob, InstanceResourceRef,
    InstanceResourceView, LinkMode, ResourceKind, ResourceMetadata,
};
use silex_core::config::InstanceIsolationOverride;
use silex_core::instance::{LoaderKind, LoaderSpec, WorldGameMode};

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
fn parse_instance_config_form_validates_bounds_and_splits_jvm_args() -> Result<(), String> {
    let cfg = parse_instance_config_form(InstanceConfigFormInput {
        isolation: InstanceIsolationOverride::ForceIsolated,
        java_path: Some(PathBuf::from("C:\\Java\\bin\\java.exe")),
        min_mem_raw: "1024",
        max_mem_raw: "4096",
        win_w_raw: "1280",
        win_h_raw: "720",
        jvm_args_raw: " -XX:+UseG1GC   -Dfile.encoding=UTF-8 ",
    })?;
    assert_eq!(cfg.isolation, InstanceIsolationOverride::ForceIsolated);
    assert_eq!(cfg.min_memory_mb, Some(1024));
    assert_eq!(cfg.max_memory_mb, Some(4096));
    assert_eq!(cfg.window_width, Some(1280));
    assert_eq!(cfg.window_height, Some(720));
    assert_eq!(
        cfg.custom_jvm_args,
        vec![
            "-XX:+UseG1GC".to_owned(),
            "-Dfile.encoding=UTF-8".to_owned()
        ]
    );

    let bad_range = parse_instance_config_form(InstanceConfigFormInput {
        isolation: InstanceIsolationOverride::Inherit,
        java_path: None,
        min_mem_raw: "4096",
        max_mem_raw: "1024",
        win_w_raw: "",
        win_h_raw: "",
        jvm_args_raw: "",
    });
    assert!(bad_range.is_err());

    let bad_zero = parse_instance_config_form(InstanceConfigFormInput {
        isolation: InstanceIsolationOverride::Inherit,
        java_path: None,
        min_mem_raw: "0",
        max_mem_raw: "",
        win_w_raw: "",
        win_h_raw: "",
        jvm_args_raw: "",
    });
    assert!(bad_zero.is_err());
    Ok(())
}

#[test]
fn custom_icon_validation_and_resolution_work() {
    assert_eq!(
        validate_custom_icon_path(Path::new("C:/icons/my-pack.PNG")),
        Ok("png")
    );
    assert_eq!(
        validate_custom_icon_path(Path::new("cover.webp")),
        Ok("webp")
    );
    assert_eq!(
        validate_custom_icon_path(Path::new("bad.exe")),
        Err("versions.icon_invalid_format")
    );
    assert_eq!(
        validate_custom_icon_path(Path::new("noext")),
        Err("versions.icon_invalid_format")
    );

    let inst_dir = Path::new("C:/silex/instances/demo");
    assert_eq!(resolve_instance_icon_path(inst_dir, None), None);
    assert_eq!(
        resolve_instance_icon_path(inst_dir, Some(Path::new(""))),
        None
    );
    assert_eq!(
        resolve_instance_icon_path(inst_dir, Some(Path::new("icon.png"))),
        Some(inst_dir.join("icon.png"))
    );
    let abs = Path::new("D:/custom/avatar.jpg");
    assert_eq!(
        resolve_instance_icon_path(inst_dir, Some(abs)),
        Some(abs.to_path_buf())
    );
}

#[test]
fn export_filename_sanitizes_unsafe_chars_and_uses_defaults() {
    use silex_content::modpack::ExportFormat;

    assert_eq!(
        build_export_filename("survival-1-21-4", "1.2.0", ExportFormat::SilexZip),
        "survival-1-21-4-1.2.0.zip"
    );
    assert_eq!(
        build_export_filename("survival-1-21-4", "1.2.0", ExportFormat::Mrpack),
        "survival-1-21-4-1.2.0.mrpack"
    );
    assert_eq!(
        build_export_filename("  my pack/dev:*?  ", "  v2 0 beta  ", ExportFormat::Mrpack),
        "my-pack-dev-v2-0-beta.mrpack"
    );
    assert_eq!(
        build_export_filename("///", "...", ExportFormat::SilexZip),
        "instance-1.0.0.zip"
    );
}

#[test]
fn rename_and_duplicate_validation_enforce_non_empty_and_change() {
    assert_eq!(
        validate_rename_name("Survival", "   "),
        Err("versions.rename_empty_error")
    );
    assert_eq!(
        validate_rename_name("Survival", "  Survival  "),
        Err("versions.rename_unchanged_hint")
    );
    assert_eq!(
        validate_rename_name("Survival", "  Survival Plus "),
        Ok("Survival Plus".to_owned())
    );

    assert_eq!(
        validate_duplicate_name("  "),
        Err("versions.duplicate_empty_error")
    );
    assert_eq!(
        validate_duplicate_name("  Test Copy "),
        Ok("Test Copy".to_owned())
    );
}

#[test]
fn infer_dir_display_name_handles_normal_and_root_paths() {
    assert_eq!(
        infer_dir_display_name(Path::new("C:/Games/.minecraft")),
        ".minecraft"
    );
    assert_eq!(infer_dir_display_name(Path::new("D:/Packs/ATM10")), "ATM10");
    assert_eq!(infer_dir_display_name(Path::new("")), "Imported Instance");
}

#[test]
fn external_probe_summary_and_request_builder_preserve_detected_metadata() {
    assert_eq!(
        format_external_probe_summary("1.21.4", &LoaderSpec::vanilla()),
        "MC 1.21.4"
    );
    assert_eq!(
        format_external_probe_summary("1.21.1", &LoaderSpec::new(LoaderKind::Fabric, "0.16.10")),
        "MC 1.21.1 · Fabric 0.16.10"
    );

    let candidate = ExternalVersionCandidate {
        id: "1.21.1-Fabric".to_owned(),
        suggested_name: "My Fabric Pack".to_owned(),
        mc_version: "1.21.1".to_owned(),
        loader: LoaderSpec::new(LoaderKind::Fabric, "0.16.10"),
        game_dir: PathBuf::from("C:/Games/MyPack/.minecraft"),
        icon_path: Some(PathBuf::from("C:/Games/MyPack/icon.png")),
    };

    let req_default =
        build_external_import_request(ExternalLayoutKind::MultiMcOrPrism, &candidate, "   ");
    assert_eq!(
        req_default.source_dir,
        Path::new("C:/Games/MyPack/.minecraft")
    );
    assert_eq!(req_default.name, "My Fabric Pack");
    assert_eq!(req_default.mc_version, "1.21.1");
    assert_eq!(
        req_default.loader,
        LoaderSpec::new(LoaderKind::Fabric, "0.16.10")
    );
    assert!(req_default.include_saves);
    assert_eq!(
        req_default.icon_path,
        Some(PathBuf::from("C:/Games/MyPack/icon.png"))
    );
    assert_eq!(
        req_default.detected_layout,
        Some(ExternalLayoutKind::MultiMcOrPrism)
    );

    let req_custom = build_external_import_request(
        ExternalLayoutKind::MultiMcOrPrism,
        &candidate,
        "  Custom Name ",
    );
    assert_eq!(req_custom.name, "Custom Name");
}

#[test]
fn loader_badge_label_formats_all_loader_kinds() {
    assert_eq!(loader_badge_label(&LoaderSpec::vanilla()), None);
    assert_eq!(
        loader_badge_label(&LoaderSpec::new(LoaderKind::Fabric, "0.16.10")),
        Some("Fabric 0.16.10".to_owned())
    );
    assert_eq!(
        loader_badge_label(&LoaderSpec::new(LoaderKind::NeoForge, "21.1.72")),
        Some("NeoForge 21.1.72".to_owned())
    );
    assert_eq!(
        loader_badge_label(&LoaderSpec::new(LoaderKind::Forge, "47.3.0")),
        Some("Forge 47.3.0".to_owned())
    );
    assert_eq!(
        loader_badge_label(&LoaderSpec::new(LoaderKind::OptiFine, "HD_U_I7")),
        Some("OptiFine HD_U_I7".to_owned())
    );
}

#[test]
fn format_play_time_minutes_handles_zero_seconds_minutes_and_hours() {
    assert_eq!(format_play_time_minutes(0), "");
    assert_eq!(format_play_time_minutes(45), "<1m");
    assert_eq!(format_play_time_minutes(600), "10m");
    assert_eq!(format_play_time_minutes(3_900), "1h 5m");
}

#[test]
fn resources_store_filters_by_kind_and_metadata_keyword() {
    let mut state = ResourcesStoreState::new();
    let make_view = |rel: &str, kind: ResourceKind, name: &str, author: &str| {
        let mut metadata = ResourceMetadata::fallback(kind, name);
        metadata.authors = vec![author.to_owned()];
        InstanceResourceView {
            reference: InstanceResourceRef {
                instance_id: "inst-a".to_owned(),
                relative_path: rel.to_owned(),
                blob_sha256: "a".repeat(64),
                kind,
                enabled: true,
                link_mode: LinkMode::HardLink,
                updated_at: 0,
            },
            blob: Some(IndexedBlob {
                hashes: BlobHashes {
                    sha1: "b".repeat(40),
                    sha256: "a".repeat(64),
                    sha512: "c".repeat(128),
                    size: 1024,
                },
                metadata,
                modrinth_project_id: None,
                modrinth_version_id: None,
                created_at: 0,
                updated_at: 0,
            }),
        }
    };

    state.active.items = vec![
        make_view(
            "mods/sodium.jar",
            ResourceKind::Mod,
            "Sodium",
            "jellysquid3",
        ),
        make_view(
            "shaderpacks/bsl.zip",
            ResourceKind::ShaderPack,
            "BSL Shaders",
            "CaptTatsu",
        ),
    ];

    state.active.filter = ResourceFilterKind::Mod;
    assert_eq!(state.filtered_items().len(), 1);
    assert_eq!(
        state.filtered_items()[0].reference.relative_path,
        "mods/sodium.jar"
    );

    state.active.filter = ResourceFilterKind::All;
    state.active.search_query = "capttatsu".to_owned();
    assert_eq!(state.filtered_items().len(), 1);
    assert_eq!(
        state.filtered_items()[0].reference.relative_path,
        "shaderpacks/bsl.zip"
    );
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
