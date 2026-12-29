//! `silex-content::modrinth` 单元测试路由。

#[path = "modrinth/client_api.rs"]
mod client_api;
#[path = "modrinth/client_resilience.rs"]
mod client_resilience;
#[path = "modrinth/installer.rs"]
mod installer;
#[path = "modrinth/update_precheck.rs"]
mod update_precheck;
