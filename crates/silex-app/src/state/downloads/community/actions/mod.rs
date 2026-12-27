//! Modrinth 搜索、分页、项目详情与前置依赖预检异步动作入口。

pub(crate) mod cache;
mod detail;
mod search;

pub(crate) use detail::open_project_detail;
pub(crate) use search::{search_page, search_projects, switch_project_type_and_search};
