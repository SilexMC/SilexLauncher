//! `silex-content` 内容生态相关调试子命令入口。

mod modrinth;
mod resource;

pub(crate) use modrinth::{ModrinthAction, run as run_modrinth};
pub(crate) use resource::{ResourceAction, run as run_resource};
