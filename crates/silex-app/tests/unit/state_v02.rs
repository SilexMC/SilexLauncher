//! v0.2 状态层单元测试（方案 A 实例辅助、资源筛选、Modrinth 查询构造与新任务阶段）。

use silex_content::modrinth::ProjectType;
use silex_content::store::{
    BlobHashes, IndexedBlob, InstanceResourceRef, InstanceResourceView, LinkMode, ResourceKind,
    ResourceMetadata,
};
use silex_core::instance::{LoaderKind, LoaderSpec};
use tokio_util::sync::CancellationToken;

use crate::state::{
    DownloadCategory, DownloadTaskItem, DownloadTaskStage, DownloadTaskStatus, ModrinthStoreState,
    ResourceFilterKind, ResourcesStoreState, category_to_project_type, format_play_time_minutes,
    loader_badge_label,
};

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
fn category_to_project_type_maps_five_community_categories() {
    assert_eq!(
        category_to_project_type(DownloadCategory::Mods),
        Some(ProjectType::Mod)
    );
    assert_eq!(
        category_to_project_type(DownloadCategory::Modpacks),
        Some(ProjectType::Modpack)
    );
    assert_eq!(
        category_to_project_type(DownloadCategory::Datapacks),
        Some(ProjectType::DataPack)
    );
    assert_eq!(
        category_to_project_type(DownloadCategory::Resourcepacks),
        Some(ProjectType::ResourcePack)
    );
    assert_eq!(
        category_to_project_type(DownloadCategory::Shaders),
        Some(ProjectType::Shader)
    );
    assert_eq!(category_to_project_type(DownloadCategory::Minecraft), None);
    assert_eq!(category_to_project_type(DownloadCategory::Tasks), None);
}

#[test]
fn modrinth_store_builds_normalized_search_query() {
    let mut state = ModrinthStoreState::new();
    state.project_type = ProjectType::Mod;
    state.query = "  sodium  ".to_owned();
    state.game_version = Some("1.21.4".to_owned());
    state.loader = Some("fabric".to_owned());
    state.category = Some("optimization".to_owned());
    state.offset = 20;
    state.limit = 15;

    let query = state.build_search_query();
    assert_eq!(query.query.as_deref(), Some("sodium"));
    assert_eq!(query.project_type, Some(ProjectType::Mod));
    assert_eq!(query.game_versions, vec!["1.21.4".to_owned()]);
    assert_eq!(query.loaders, vec!["fabric".to_owned()]);
    assert_eq!(query.categories, vec!["optimization".to_owned()]);
    assert_eq!(query.offset, 20);
    assert_eq!(query.limit, 15);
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

    state.items = vec![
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

    state.filter = ResourceFilterKind::Mod;
    assert_eq!(state.filtered_items().len(), 1);
    assert_eq!(
        state.filtered_items()[0].reference.relative_path,
        "mods/sodium.jar"
    );

    state.filter = ResourceFilterKind::All;
    state.search_query = "capttatsu".to_owned();
    assert_eq!(state.filtered_items().len(), 1);
    assert_eq!(
        state.filtered_items()[0].reference.relative_path,
        "shaderpacks/bsl.zip"
    );
}

#[test]
fn download_task_supports_v02_content_and_loader_stages() {
    let mut task = DownloadTaskItem::new_running("t-1", "1.21.4", CancellationToken::new());
    task.stage = DownloadTaskStage::InstallingLoader;
    assert_eq!(task.status, DownloadTaskStatus::Running);
    task.stage = DownloadTaskStage::RunningProcessor;
    task.stage = DownloadTaskStage::InstallingContent;
    assert_eq!(task.progress_ratio(), 0.0);
}
