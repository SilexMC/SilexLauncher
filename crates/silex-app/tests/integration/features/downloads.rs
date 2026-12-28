//! 下载中心切片纯逻辑测试（任务进度聚合、速率格式化与 Loader 互斥/共存规则）。

use std::path::PathBuf;

use silex_app::test_support::features::downloads::{
    DownloadTaskItem, DownloadTaskStage, DownloadTaskStatus, InstallTaskEvent, LoaderCompatNote,
    LoaderInstallSelection, format_speed,
};
use silex_core::instance::LoaderKind;
use silex_core::minecraft::InstallEvent;
use silex_core::net::DownloadProgressEvent;
use tokio_util::sync::CancellationToken;

#[test]
fn download_task_aggregates_install_events_into_progress() {
    let mut task = DownloadTaskItem::new_running("task-1", "1.21.4", CancellationToken::new());

    task.apply_event(&InstallEvent::DownloadingFiles { total_files: 4 });
    assert_eq!(task.stage, DownloadTaskStage::DownloadingFiles);
    assert_eq!(task.remaining_files(), 4);

    task.apply_event(&InstallEvent::DownloadProgress(
        DownloadProgressEvent::Completed {
            destination: PathBuf::from("a.jar"),
            bytes: 1024,
            source_url: "https://example.invalid/a.jar".to_owned(),
        },
    ));
    task.apply_event(&InstallEvent::DownloadProgress(
        DownloadProgressEvent::Skipped {
            destination: PathBuf::from("b.jar"),
            bytes: 2048,
        },
    ));

    assert_eq!(task.completed_files, 2);
    assert_eq!(task.remaining_files(), 2);
    assert_eq!(task.downloaded_bytes, 3072);
    assert!((task.progress_ratio() - 0.5).abs() < f32::EPSILON);

    task.apply_event(&InstallEvent::Completed {
        total_files: 4,
        downloaded_files: 3,
        skipped_files: 1,
    });
    assert_eq!(task.status, DownloadTaskStatus::Completed);
    assert!((task.progress_ratio() - 1.0).abs() < f32::EPSILON);
}

#[test]
fn format_speed_scales_bytes_kilobytes_and_megabytes() {
    assert_eq!(format_speed(512), "512 B/s");
    assert_eq!(format_speed(2048), "2 KB/s");
    assert_eq!(format_speed(5 * 1024 * 1024), "5.0 MB/s");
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

#[test]
fn loader_selection_enforces_mutual_exclusion_and_forge_optifine_coexistence() {
    let mut sel = LoaderInstallSelection::default();
    assert_eq!(sel.summary_label(), None);
    assert_eq!(sel.compat_note(LoaderKind::OptiFine), None);

    // 选 Fabric 后 OptiFine 提示互斥
    sel.select_loader(LoaderKind::Fabric, "0.16.10".to_owned());
    assert_eq!(sel.selected_version(LoaderKind::Fabric), Some("0.16.10"));
    assert_eq!(
        sel.compat_note(LoaderKind::OptiFine),
        Some(LoaderCompatNote::IncompatibleWithFabric)
    );
    assert_eq!(sel.summary_label(), Some("Fabric 0.16.10".to_owned()));

    // 选 OptiFine 会自动清除 Fabric
    sel.select_loader(LoaderKind::OptiFine, "HD_U_I7".to_owned());
    assert_eq!(sel.selected_version(LoaderKind::Fabric), None);
    assert_eq!(sel.selected_version(LoaderKind::OptiFine), Some("HD_U_I7"));
    assert_eq!(
        sel.compat_note(LoaderKind::Fabric),
        Some(LoaderCompatNote::IncompatibleWithOptiFine)
    );
    assert_eq!(
        sel.compat_note(LoaderKind::NeoForge),
        Some(LoaderCompatNote::IncompatibleWithOptiFine)
    );
    assert_eq!(
        sel.compat_note(LoaderKind::Forge),
        Some(LoaderCompatNote::CoexistsWithForge)
    );
    assert_eq!(sel.summary_label(), Some("OptiFine HD_U_I7".to_owned()));

    // 选 Forge 保留 OptiFine（共存）
    sel.select_loader(LoaderKind::Forge, "47.3.0".to_owned());
    assert_eq!(sel.selected_version(LoaderKind::Forge), Some("47.3.0"));
    assert_eq!(sel.selected_version(LoaderKind::OptiFine), Some("HD_U_I7"));
    assert_eq!(
        sel.summary_label(),
        Some("Forge 47.3.0 + OptiFine HD_U_I7".to_owned())
    );

    // 清除 Forge 后 OptiFine 仍保留，随后选 NeoForge 会清空 OptiFine
    sel.clear_loader(LoaderKind::Forge);
    assert_eq!(sel.selected_version(LoaderKind::Forge), None);
    assert_eq!(sel.selected_version(LoaderKind::OptiFine), Some("HD_U_I7"));
    sel.select_loader(LoaderKind::NeoForge, "21.1.72".to_owned());
    assert_eq!(sel.selected_version(LoaderKind::NeoForge), Some("21.1.72"));
    assert_eq!(sel.selected_version(LoaderKind::OptiFine), None);
    assert_eq!(
        sel.compat_note(LoaderKind::OptiFine),
        Some(LoaderCompatNote::IncompatibleWithNeoForge)
    );

    // 清除 NeoForge 后回到纯原版状态
    sel.clear_loader(LoaderKind::NeoForge);
    assert_eq!(sel.summary_label(), None);

    // 反向验证：先选 Forge 时 OptiFine 提示可共存，选中 Forge 后再选 OptiFine 两者均保留
    sel.select_loader(LoaderKind::Forge, "47.3.0".to_owned());
    assert_eq!(
        sel.compat_note(LoaderKind::OptiFine),
        Some(LoaderCompatNote::CoexistsWithForge)
    );
    sel.select_loader(LoaderKind::OptiFine, "HD_U_I7".to_owned());
    assert_eq!(
        sel.summary_label(),
        Some("Forge 47.3.0 + OptiFine HD_U_I7".to_owned())
    );
}

#[test]
fn download_task_apply_task_event_tracks_combined_loader_pipeline() {
    let mut sel = LoaderInstallSelection::default();
    sel.select_loader(LoaderKind::Forge, "47.3.0".to_owned());
    let mut task = DownloadTaskItem::new_combined(
        "t-combined",
        "1.20.1",
        "My Forge Pack",
        sel,
        CancellationToken::new(),
    );
    assert_eq!(task.instance_name, "My Forge Pack");

    task.apply_task_event(&InstallTaskEvent::Vanilla(InstallEvent::DownloadingFiles {
        total_files: 10,
    }));
    assert_eq!(task.stage, DownloadTaskStage::DownloadingFiles);
    assert_eq!(task.total_files, 10);

    // 原版阶段完成不应把联合任务直接置为 Completed
    task.apply_task_event(&InstallTaskEvent::Vanilla(InstallEvent::Completed {
        total_files: 10,
        downloaded_files: 8,
        skipped_files: 2,
    }));
    assert_eq!(task.status, DownloadTaskStatus::Running);
    assert_eq!(task.stage_detail, None);

    // 切入 Loader 阶段并重置进度计数
    task.apply_task_event(&InstallTaskEvent::Stage(
        DownloadTaskStage::InstallingLoader,
        Some("Fabric 0.16.10".to_owned()),
    ));
    assert_eq!(task.stage, DownloadTaskStage::InstallingLoader);
    assert_eq!(task.stage_detail.as_deref(), Some("Fabric 0.16.10"));

    task.apply_task_event(&InstallTaskEvent::FilesTotal(4));
    assert_eq!(task.completed_files, 0);
    assert_eq!(task.total_files, 4);

    task.apply_task_event(&InstallTaskEvent::DownloadProgress(
        DownloadProgressEvent::Completed {
            destination: PathBuf::from("lib-1.jar"),
            source_url: "https://example.invalid/lib-1.jar".to_owned(),
            bytes: 2048,
        },
    ));
    assert_eq!(task.completed_files, 1);
    assert_eq!(task.downloaded_bytes, 2048);
    assert!((task.progress_ratio() - 0.25).abs() < f32::EPSILON);

    task.apply_task_event(&InstallTaskEvent::Stage(
        DownloadTaskStage::RunningProcessor,
        Some("Forge".to_owned()),
    ));
    assert_eq!(task.stage, DownloadTaskStage::RunningProcessor);
    assert_eq!(task.stage_detail.as_deref(), Some("Forge"));

    task.apply_task_event(&InstallTaskEvent::Completed);
    assert_eq!(task.status, DownloadTaskStatus::Completed);
    assert_eq!(task.stage, DownloadTaskStage::Completed);
    assert_eq!(task.stage_detail, None);
    assert_eq!(task.progress_ratio(), 1.0);
}
