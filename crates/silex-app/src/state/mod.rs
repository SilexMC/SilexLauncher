//! `silex-app` 纯业务状态层。
//!
//! 顶层收敛为 1 个根模块（`app`）与 2 个高内聚业务域：
//! - `instances`：独立实例管理、实例内容与全局资源库、单人世界存档；
//! - `downloads`：原版清单、四大 Loader 联合安装、任务队列与社区资源发现。
//!
//! （账号、会话启动与日志、全局设置已迁入垂直切片 `features::accounts`、`features::session`、`features::settings`。）
//!
//! 本模块严禁包含任何视图渲染代码。

pub(crate) mod app;
pub(crate) mod downloads;
pub(crate) mod instances;

pub(crate) use app::{AppState, NavRoute, ToastKind};
