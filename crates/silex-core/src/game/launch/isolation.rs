//! 方案 A 独立实例工作目录/原生库目录解析与旧版隔离重导出。

use std::path::PathBuf;

use crate::platform::config::StorageLayout;
pub use crate::platform::config::isolation::{InstanceIsolationOverride, resolve_game_dir};

/// 方案 A：恒定返回独立实例仓目录 `<silex_root>/instances/<instance_id>` 作为 `--gameDir`。
pub fn resolve_instance_game_dir(layout: &StorageLayout, instance_id: &str) -> PathBuf {
    layout.instance_dir(instance_id)
}

/// 方案 A：返回独立实例专属原生动态库解压目录 `<silex_root>/instances/<instance_id>/natives`。
pub fn resolve_instance_natives_dir(layout: &StorageLayout, instance_id: &str) -> PathBuf {
    layout.instance_dir(instance_id).join("natives")
}
