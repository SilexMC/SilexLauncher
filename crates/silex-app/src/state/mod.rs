//! `silex-app` 纯业务状态层。
//!
//! 顶层收敛为 2 个根模块（`app` / `settings`）与 4 个高内聚业务域：
//! - `accounts`：玩家身份与认证流程；
//! - `instances`：独立实例管理、实例内容与全局资源库、单人世界存档；
//! - `downloads`：原版清单、四大 Loader 联合安装、任务队列与社区资源发现；
//! - `session`：游戏启动管线与跨窗口实时脱敏日志。
//!
//! 本模块严禁包含任何视图渲染代码。

pub(crate) mod accounts;
pub(crate) mod app;
pub(crate) mod downloads;
pub(crate) mod instances;
mod network;
pub(crate) mod session;
pub(crate) mod settings;

pub(crate) use app::{AppState, NavRoute, ToastKind};
