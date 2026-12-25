//! `silex-content` 内容生态相关调试子命令入口。

mod resource;

pub(crate) use resource::{ResourceAction, run as run_resource};
