//! 业务垂直切片集成测试。

#[path = "features/accounts.rs"]
mod accounts;
#[path = "features/community.rs"]
mod community;
#[path = "features/downloads.rs"]
mod downloads;
#[path = "features/instances.rs"]
mod instances;
#[path = "features/session.rs"]
mod session;
#[path = "features/settings.rs"]
mod settings;
