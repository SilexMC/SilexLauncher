//! 离线模式本地轻量 Yggdrasil 皮肤服务门面。

mod protocol;
mod server;

pub use server::{OfflineSkinProfile, OfflineSkinServer};
