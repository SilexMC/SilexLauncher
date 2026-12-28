//! 轻量级 Toast 通知数据结构与显示时长契约。

use std::time::Duration;

/// 轻量级 Toast 提示严重级别。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum ToastKind {
    /// 常规信息。
    Info,
    /// 成功反馈。
    Success,
    /// 警告提示。
    Warning,
    /// 错误提示。
    Error,
}

impl ToastKind {
    /// 返回对应严重级别的默认自动消失时长。
    pub(crate) fn default_ttl(self) -> Duration {
        match self {
            Self::Error => Duration::from_secs(5),
            Self::Info | Self::Success | Self::Warning => Duration::from_millis(3500),
        }
    }
}

/// 单条界面 Toast 通知。
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) struct ToastItem {
    /// 递增唯一标识。
    pub(crate) id: u64,
    /// 提示级别。
    pub(crate) kind: ToastKind,
    /// 本地化展示文案。
    pub(crate) message: String,
}
