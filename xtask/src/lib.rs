//! `xtask`：SilexLauncher 跨平台工程治理与静态架构门禁核心库。
//!
//! 基于 `syn` AST 与 `toml` 解析器，对全工作区执行无绕过的静态检查：
//! - 代码卫生与物理边界：防巨石文件安全阀（<= 1000 行）、零 `mod.rs`、零 `src/` 测试文件、零内联测试块、零 `#[allow]`、白名单外零 `#[expect]`、零 Emoji、`unsafe` 围栏
//! - 防腐化静态围栏：禁止薄重导出兼容壳、白名单外禁止 `std::os::unix::fs::symlink`、`async` 上下文禁止同步阻塞 I/O（`std::fs` / `rusqlite`）、`silex-app` `std::fs` 访问白名单、`silex-app` `.detach()` 棘轮预算门禁、`.listener(...)` 闭包内禁止 `cx.entity()`（防 GPUI 实体重入 panic）
//! - 严格架构 DAG：4-Crate 依赖禁令 + 4 个 crate 内部单向分层白名单 + `silex-app/src/features` 切片无环与分层校验
//! - 国际化一致性：`crates/silex-app/locales/*.yml` 7 语种键集合与 `%{var}` 占位符对齐

#![forbid(unsafe_code)]

mod ast_check;
mod dag;
mod doc_links;
mod doc_sync;
mod fs_walk;
mod i18n;
mod layout;
mod rules;

use std::path::Path;

pub use ast_check::{AstFileReport, ModuleShape, inspect_rust_source};
pub use doc_links::extract_markdown_links;
pub use doc_sync::{DocSyncHint, run_doc_sync, suggest_doc_updates};
pub use layout::check_commit_message;

/// 单条静态门禁检查报告。
#[derive(Debug, Default)]
pub struct CheckReport {
    /// 收集到的违规项列表。
    pub violations: Vec<String>,
}

impl CheckReport {
    /// 追加一条违规记录。
    pub(crate) fn push(&mut self, msg: impl Into<String>) {
        self.violations.push(msg.into());
    }

    /// 合并另一份检查报告。
    pub(crate) fn merge(&mut self, other: Self) {
        self.violations.extend(other.violations);
    }

    /// 是否全部通过（零违规）。
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.violations.is_empty()
    }
}

/// 运行完整架构与代码卫生静态门禁（代码卫生 + AST 检查 + DAG 架构边界 + i18n 一致性 + 文档断链）。
pub fn run_arch_check(repo_root: &Path) -> CheckReport {
    let mut report = CheckReport::default();
    report.merge(layout::check_layout_and_hygiene(repo_root));
    report.merge(dag::check_workspace_and_module_dags(repo_root));
    report.merge(i18n::check_locales(repo_root));
    report.merge(doc_links::check_doc_links(repo_root));
    report
}

/// 仅运行 4-Crate 依赖边界与全仓模块 DAG 检查。
pub fn check_dag_only(repo_root: &Path) -> CheckReport {
    dag::check_workspace_and_module_dags(repo_root)
}

/// 仅运行 7 语种国际化键与占位符一致性检查。
pub fn check_i18n_only(repo_root: &Path) -> CheckReport {
    i18n::check_locales(repo_root)
}
