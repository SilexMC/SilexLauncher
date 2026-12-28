//! `silex-app` 单入口集成测试二进制（1:1 镜像 `src/` 模块拓扑）。

#[path = "integration/features.rs"]
mod features;
#[path = "integration/infra.rs"]
mod infra;
#[path = "integration/ui.rs"]
mod ui;
