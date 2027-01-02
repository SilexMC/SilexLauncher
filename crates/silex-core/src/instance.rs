//! 独立实例管理与本地版本覆写配置域。
//!
//! - 方案 A 独立实例仓：[`manifest`]（`InstanceManifest` / `LoaderSpec` / `InstanceRecord`）、
//!   [`manager`]（[`InstanceManager`] 完整 CRUD、按最后游玩时间排序与游玩时长统计）与
//!   [`world`]（单人世界存档 NBT 解析）。方案 A 核心模块对 `crate::launch` 保持**零反向依赖**
//!   （严格单向 `launch -> instance`）。
//! - 兼容边界：[`model`] 保留单版本覆写配置模型。

mod id_alloc;
mod install;
mod lock;
mod manager;
mod manifest;
mod model;
pub mod world;

pub use manager::{CreateInstanceRequest, InstanceManager, ManagedInstancesReport};
pub use manifest::{
    INSTANCE_MANIFEST_FILE_NAME, InstanceManifest, InstanceRecord, LoaderKind, LoaderSpec,
};
pub use model::{
    DEFAULT_MAX_MEMORY_MB, DEFAULT_MIN_MEMORY_MB, DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH,
    INSTANCE_CONFIG_FILE_NAME, InstanceConfig, ResolvedInstanceSettings, SkippedInstance,
};
pub use world::{
    LEVEL_DAT_FILE_NAME, ScanWorldsReport, SkippedWorld, WORLD_ICON_FILE_NAME, WorldDifficulty,
    WorldGameMode, WorldImportFailure, WorldImportFailureKind, WorldImportReport, WorldSummary,
    WorldVersionInfo, import_world_path, import_world_paths, load_world, scan_instance_worlds,
    scan_worlds,
};
