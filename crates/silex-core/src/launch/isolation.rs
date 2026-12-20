//! 版本隔离策略覆写与游戏工作目录解析。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::IsolationPolicy;

/// 单个版本/实例对全局版本隔离策略的覆写选项。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstanceIsolationOverride {
    /// 继承全局设置。
    #[default]
    Inherit,
    /// 强制隔离到该版本独立目录。
    ForceIsolated,
    /// 强制共享 `.minecraft` 根目录。
    ForceShared,
}

/// 按全局策略与单版本覆写解析最终传递给 `--gameDir` 的工作目录。
///
/// 公共大体积资产（`assets/`、`libraries/`）始终位于 `mc_root` 下全局共享，不受隔离影响。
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_game_dir_with_global_and_override_policies() {
        let root = Path::new("mc_root");

        assert_eq!(
            resolve_game_dir(
                root,
                "1.21.4",
                IsolationPolicy::Isolated,
                InstanceIsolationOverride::Inherit
            ),
            PathBuf::from("mc_root").join("versions").join("1.21.4")
        );

        assert_eq!(
            resolve_game_dir(
                root,
                "1.21.4",
                IsolationPolicy::Isolated,
                InstanceIsolationOverride::ForceShared
            ),
            PathBuf::from("mc_root")
        );

        assert_eq!(
            resolve_game_dir(
                root,
                "1.21.4",
                IsolationPolicy::Shared,
                InstanceIsolationOverride::ForceIsolated
            ),
            PathBuf::from("mc_root").join("versions").join("1.21.4")
        );
    }
}
