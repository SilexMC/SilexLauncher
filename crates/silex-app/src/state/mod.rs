//! `silex-app` 纯状态层与 60 ms 节流桥接器。
//!
//! 本模块封装全部与 `silex-core` / `silex-content` 交互的异步动作与高频事件合流，严禁包含任何视图渲染代码。

pub(crate) mod accounts;
pub(crate) mod app;
pub(crate) mod downloads;
pub(crate) mod launch;
pub(crate) mod logs;
pub(crate) mod modrinth;
pub(crate) mod resources;
pub(crate) mod settings;
pub(crate) mod throttle;
pub(crate) mod versions;
pub(crate) mod worlds;

#[allow(unused_imports)]
pub(crate) use accounts::{AccountMenuView, AccountStoreState, AddAccountTab, DeviceCodeState};
#[allow(unused_imports)]
pub(crate) use app::{AppState, NavRoute, ToastItem, ToastKind};
#[allow(unused_imports)]
pub(crate) use downloads::{
    CONFIGURABLE_LOADERS, DownloadCategory, DownloadStoreState, DownloadTaskItem,
    DownloadTaskStage, DownloadTaskStatus, InstallTaskEvent, LoaderCompatNote,
    LoaderInstallSelection, LoaderListSlot, loader_display_name,
};
#[allow(unused_imports)]
pub(crate) use logs::{LogEntry, LogFilter, LogRingBuffer, LogStore, MAX_LOG_LINES};
#[allow(unused_imports)]
pub(crate) use modrinth::{
    FilterOption, ModrinthStoreState, PaginationInfo, VersionMcGroup, build_install_target,
    category_options_for, category_to_project_type, compute_pagination, format_compact_count,
    format_file_size, group_versions_by_mc, loader_options_for, required_dependency_count,
};
#[allow(unused_imports)]
pub(crate) use resources::{
    ResourceFilterKind, ResourcesStoreState,
    helpers::{
        count_by_filter, detect_image_format, format_authors_summary, infer_import_kind,
        resource_display_name, resource_file_name, reusable_global_blobs, suggest_blob_filename,
    },
};
#[allow(unused_imports)]
pub(crate) use throttle::{
    DEFAULT_CHANNEL_CAPACITY, DEFAULT_MAX_BATCH_SIZE, DEFAULT_THROTTLE_INTERVAL, ThrottledReceiver,
    ThrottledSender, throttled_channel,
};
#[allow(unused_imports)]
pub(crate) use versions::{
    InstanceDetailTab, InstanceSort, LaunchPhase, VersionStoreState, format_play_time_localized,
    format_play_time_minutes,
    helpers::{
        SUPPORTED_ICON_EXTENSIONS, build_export_filename, infer_dir_display_name,
        resolve_instance_icon_path, validate_custom_icon_path, validate_duplicate_name,
        validate_external_import_form, validate_rename_name,
    },
    loader_badge_label,
};
#[allow(unused_imports)]
pub(crate) use worlds::{
    WorldsStoreState,
    helpers::{
        current_unix_ms, format_last_played_relative, format_unix_date_utc,
        world_difficulty_i18n_key, world_game_mode_i18n_key,
    },
};
