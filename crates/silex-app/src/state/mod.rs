//! `silex-app` 纯业务状态层。
//!
//! 顶层已收敛为根状态协调器（`app`）；原 `downloads`、`accounts`、`session`、`settings`、`instances`
//! 与社区资源发现模块均已迁入 `features::*` 垂直切片。
//!
//! 本模块严禁包含任何视图渲染代码。

pub(crate) mod app;

pub(crate) use app::{AppState, NavRoute, ToastKind};
