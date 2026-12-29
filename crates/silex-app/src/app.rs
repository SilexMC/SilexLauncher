//! L2 应用内核层：共享服务、应用根状态、下载任务队列、路由导航、Toast 通知、偏好同步、启动维护与跨页组件。

pub(crate) mod downloads;
pub(crate) mod maintenance;
pub(crate) mod navigation;
pub(crate) mod preferences;
pub(crate) mod services;
pub(crate) mod state;
pub(crate) mod toast;
pub(crate) mod widgets;

pub(crate) use navigation::{NavRoute, SettingsSection};
pub(crate) use state::AppState;
pub(crate) use toast::ToastKind;
