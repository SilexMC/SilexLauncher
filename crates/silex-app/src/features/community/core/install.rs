//! Modrinth 资源下载安装、在线 `.mrpack` 整合包安装与本地整合包导入异步动作入口。

mod exec;
mod modpack;
pub(crate) mod plan;

pub(crate) use self::exec::install_project_version;
pub(crate) use self::modpack::{import_mrpack_file, install_modpack_version};
pub(crate) use self::plan::quick_install_project;
