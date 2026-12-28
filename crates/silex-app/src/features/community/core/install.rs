//! Modrinth 资源下载安装、在线 `.mrpack` 整合包安装与本地整合包导入异步动作入口。

mod exec;
mod modpack;
mod plan;

pub(crate) use self::exec::install_project_version;
pub(crate) use self::modpack::{import_mrpack_file, install_modpack_version};
#[cfg(test)]
pub(crate) use self::plan::pick_best_compatible_version;
pub(crate) use self::plan::quick_install_project;

#[cfg(test)]
#[path = "../../../../tests/unit/community/install.rs"]
mod tests;
