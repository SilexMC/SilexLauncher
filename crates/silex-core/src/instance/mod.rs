//! 独立实例管理与本地版本覆写配置域。
//!
//! - 方案 A 独立实例仓：[`manifest`]（`InstanceManifest` / `LoaderSpec` / `InstanceRecord`）与
//!   [`manager`]（[`InstanceManager`] 完整 CRUD、按最后游玩时间排序与游玩时长统计）。
//! - 兼容扫描器：[`model`] 与 [`scanner`] 保留 v0.1 `<mc_root>/versions/` 兼容扫描与单版本覆写配置。

mod id_alloc;
mod lock;
pub mod manager;
pub mod manifest;
pub mod model;
pub mod scanner;
pub mod world;

pub use manager::{CreateInstanceRequest, InstanceManager, ManagedInstancesReport};
pub use manifest::{
    INSTANCE_MANIFEST_FILE_NAME, InstanceManifest, InstanceRecord, LoaderKind, LoaderSpec,
};
pub use model::{
    DEFAULT_MAX_MEMORY_MB, DEFAULT_MIN_MEMORY_MB, DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH,
    INSTANCE_CONFIG_FILE_NAME, InstanceConfig, InstanceSummary, ResolvedInstanceSettings,
    SkippedInstance,
};
pub use scanner::{ScanInstancesReport, load_instance, scan_instances};
pub use world::{
    LEVEL_DAT_FILE_NAME, ScanWorldsReport, SkippedWorld, WORLD_ICON_FILE_NAME, WorldDifficulty,
    WorldGameMode, WorldSummary, load_world, scan_instance_worlds, scan_worlds,
};
