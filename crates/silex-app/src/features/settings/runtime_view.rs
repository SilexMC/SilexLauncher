//! 设置页「语言」与「Java」运行时及托管下载面板聚合模块。

mod java_panel;
mod java_tasks;
mod sections;

pub(crate) use sections::{render_java_section, render_language_section};
