//! 版本隔离策略覆写模型（保留以兼容既有 v0.1 实例配置读取）。

use serde::{Deserialize, Serialize};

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
