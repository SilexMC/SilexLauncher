//! 版本隔离策略覆写与游戏工作目录解析。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::platform::config::{IsolationPolicy, validate_safe_id};

/// 单个版本/实例对隔离策略的覆写选项（保留以兼容既有 v0.1 实例配置读取）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstanceIsolationOverride {
    /// 继承全局设置（方案 A 下恒为隔离）。
    #[default]
    Inherit,
    /// 强制隔离到该版本独立目录。
    ForceIsolated,
    /// 兼容旧版配置字段；方案 A 全面切换完成后将由导入迁移取代。
    ForceShared,
}

/// 按策略解析传递给 `--gameDir` 的工作目录。
///
/// 公共大体积资产（`assets/`、`libraries/`）始终全局共享，不受隔离影响。
pub fn resolve_game_dir(
    mc_root: &Path,
    version_id: &str,
    global_policy: IsolationPolicy,
    override_policy: InstanceIsolationOverride,
) -> PathBuf {
    let isolated = match override_policy {
        InstanceIsolationOverride::Inherit => matches!(global_policy, IsolationPolicy::Isolated),
        InstanceIsolationOverride::ForceIsolated => true,
        InstanceIsolationOverride::ForceShared => false,
    };

    if isolated {
        mc_root.join("versions").join(version_id)
    } else {
        mc_root.to_path_buf()
    }
}

/// 校验 `version_id` 为跨平台安全单段标识符后，按策略解析 `--gameDir` 工作目录。
pub fn resolve_game_dir_checked(
    mc_root: &Path,
    version_id: &str,
    global_policy: IsolationPolicy,
    override_policy: InstanceIsolationOverride,
) -> Result<PathBuf> {
    validate_safe_id("version_id", version_id)?;
    Ok(resolve_game_dir(
        mc_root,
        version_id,
        global_policy,
        override_policy,
    ))
}
