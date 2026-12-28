//! `silex-app` 纯业务状态层。
//!
//! 顶层收敛为 1 个根模块（`app`）与 1 个高内聚业务域：
//! - `downloads`：社区资源发现（原版清单、Loader 与任务队列已迁入 `features::downloads`）。
//!
//! （账号、会话启动与日志、全局设置、实例管理与资源库已迁入 `features::*` 垂直切片。）
//!
//! 本模块严禁包含任何视图渲染代码。

pub(crate) mod app;
pub(crate) mod downloads;

pub(crate) use app::{AppState, NavRoute, ToastKind};
