//! `silex-app`：SilexLauncher 桌面应用核心库（基于 GPUI + `gpui-kit`）。

mod app;
mod features;
mod infra;
mod shell;
mod ui;

rust_i18n::i18n!("locales", fallback = "zh-CN");

/// 启动 SilexLauncher 桌面应用并进入 GPUI 事件循环。
pub fn run() {
    shell::bootstrap::run();
}

/// 仅供外部集成测试调用的内部导出，不构成稳定公共 API。
#[doc(hidden)]
pub mod test_support {
    /// 基础设施层测试导出。
    pub mod infra {
        pub use crate::infra::assets::{CUSTOM_ASSETS, SilexAssets};
        pub use crate::infra::config::{DEFAULT_MICROSOFT_CLIENT_ID, resolve_microsoft_client_id};
        pub use crate::infra::i18n::AppLocale;
        pub use crate::infra::runtime::throttle::throttled_channel;
        pub use crate::infra::runtime::{AbortOnDrop, TokioRuntime};
    }

    /// UI 主题与组件测试导出。
    pub mod ui {
        pub use crate::ui::theme::SilexTheme;
        pub use crate::ui::theme::palettes::{AccentId, SilexThemeMode, WindowBackdropMode};
        pub use crate::ui::theme::tokens::ThemeTokens;
        pub use crate::ui::widgets::progress::MemorySegments;
        pub use crate::ui::widgets::status::Tone;
    }

    /// 业务切片测试导出。
    pub mod features {
        /// 账号切片测试导出。
        pub mod accounts {
            pub use crate::features::accounts::actions::localize_auth_error;
            pub use crate::features::accounts::popover::format_short_uuid;
        }

        /// 下载中心切片测试导出。
        pub mod downloads {
            pub use crate::app::downloads::store::DownloadCategory;
            pub use crate::app::downloads::task::{
                DownloadTaskItem, DownloadTaskStage, DownloadTaskStatus,
            };
            pub use crate::features::downloads::core::actions::format_speed;
            pub use crate::features::downloads::loader::{
                InstallTaskEvent, LoaderCompatNote, LoaderInstallSelection,
            };
        }

        /// 实例切片测试导出。
        pub mod instances {
            pub use crate::app::widgets::resolve_instance_icon_path;
            pub use crate::features::instances::core::actions::{
                InstanceConfigFormInput, parse_instance_config_form,
            };
            pub use crate::features::instances::core::helpers::{
                build_export_filename, infer_dir_display_name, validate_custom_icon_path,
                validate_duplicate_name, validate_external_import_form, validate_rename_name,
            };
            pub use crate::features::instances::core::store::{
                format_play_time_minutes, loader_badge_label,
            };
            pub use crate::features::instances::core::worlds::{
                format_last_played_relative, format_unix_date_utc, world_game_mode_i18n_key,
            };
            pub use crate::features::instances::resources::helpers::{
                count_by_filter, detect_image_format, format_authors_summary, infer_import_kind,
                resource_display_name, resource_file_name, reusable_global_blobs,
                suggest_blob_filename,
            };
            pub use crate::features::instances::resources::store::{
                ResourceFilterKind, ResourcesStoreState,
            };
        }

        /// 会话与日志切片测试导出。
        pub mod session {
            pub use crate::features::session::logs_store::{
                LogFilter, LogRingBuffer, MAX_LOG_LINES,
            };
            pub use crate::features::session::prepare_runtime::apply_game_language;
        }

        /// 设置切片测试导出。
        pub mod settings {
            pub use crate::features::settings::store::{
                MAX_CONCURRENCY, MIN_CONCURRENCY, clamp_concurrency, validate_mirror_base_url,
            };
        }

        /// 社区切片测试导出。
        pub mod community {
            pub use crate::features::community::core::detail::apply::find_optimistic_detail;
            pub use crate::features::community::core::detail::deps::collect_expanded_dependency_ids;
            pub use crate::features::community::core::detail::fetch::{
                CachedSlot, ProjectBundleRequest, fetch_project_bundle,
            };
            pub use crate::features::community::core::install::plan::pick_best_compatible_version;
            pub use crate::features::community::core::installed::InstalledResourcesSnapshot;
            pub use crate::features::community::core::model::facets::{
                category_options_for, loader_options_for,
            };
            pub use crate::features::community::core::model::format::{
                collapse_single_line, compute_pagination, format_compact_count, format_file_size,
            };
            pub use crate::features::community::core::model::target::build_install_target;
            pub use crate::features::community::core::model::version_grouping::{
                available_mc_versions, build_cached_detail_groups, group_versions_by_mc,
                required_dependency_count,
            };
            pub use crate::features::community::core::prefetch::{
                BATCH_PREFETCH_LIMIT, HoverHotBundle, PrefetchBundleOutcome, PrefetchRegistry,
                SingleflightSlot, filter_batch_prefetch_ids_with_ttl, wait_for_prefetch,
            };
            pub use crate::features::community::core::store::cache::{
                CachedJson, PROJECT_CACHE_CATEGORY, PROJECT_SOFT_TTL, VERSIONS_SOFT_TTL,
                cache_get_json_stale_fallback, cache_get_json_with_meta, cache_peek_metadata,
                cache_put_json, cache_put_project_bundle, cache_put_projects_batch,
                project_cache_key, versions_cache_key,
            };
            pub use crate::features::community::core::store::l1_cache::CommunityL1Cache;
            pub use crate::features::community::core::store::{
                CommunityStoreState, category_to_project_type,
            };
            pub use crate::ui::icon_cache::{CachedIcon, IconLruCache};
        }
    }
}
