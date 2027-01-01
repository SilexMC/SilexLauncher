//! 基于 `syn` 的 Rust AST 静态分析器。
//!
//! 精确提取：
//! - 所有生产代码中的 `crate::...` / `super::...` / `self::...` 模块引用路径（包含 `use` 分组树、表达式路径与类型路径）
//! - 生产文件中的内联 `#[cfg(test)] mod ... { ... }` 测试块
//! - 生产代码中的 `unsafe` 块/函数/trait/impl
//! - 生产代码中的 `#[allow(...)]` / `#[expect(...)]` 属性（防绕过门禁）
//! - 薄重导出兼容壳判定（`pub use` 与自有定义项存在性）
//! - `std::os::unix::fs::symlink` 直接引用检测
//! - `async fn` / `async {}` 异步上下文内直接调用同步阻塞 I/O（`std::fs` / `rusqlite`）检测
//! - `std::fs` 引用检测（用于 `silex-app` 文件系统白名单）
//! - `.detach()` 方法调用计数（用于 `silex-app` 棘轮预算门禁）
//! - `.listener(...)` 闭包直接作用域内调用 `cx.entity()` 检测（防 GPUI 实体重入 panic）

use std::collections::{BTreeSet, HashSet};

use syn::visit::{self, Visit};
use syn::{
    Attribute, Expr, ExprAsync, ExprCall, ExprClosure, ExprMethodCall, ExprPath, ExprUnsafe,
    File as SynFile, ForeignItemFn, ImplItemFn, Item, ItemFn, ItemImpl, ItemMod, ItemTrait,
    ItemUse, Meta, Path as SynPath, TraitItemFn, TypePath, UseTree, Visibility,
};

/// 模块顶层项形态摘要（用于识别无自有定义项的薄重导出兼容壳）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ModuleShape {
    /// 是否包含至少一条生产代码中的 `pub use`（含 `pub(crate)` / `pub(super)` 等非私有重导出）。
    pub has_pub_use: bool,
    /// 是否包含至少一个生产代码中的自有定义项（`fn`/`struct`/`enum`/`trait`/`impl`/`const`/`static`/`type`/`mod`/`macro_rules!` 等）。
    pub has_own_definition: bool,
}

impl ModuleShape {
    /// 判断是否满足薄重导出兼容壳特征（仅有 `pub use` 且无任何自有定义项）。
    #[must_use]
    pub const fn is_thin_reexport_shell(self) -> bool {
        self.has_pub_use && !self.has_own_definition
    }
}

/// 单个 Rust 源文件的 AST 检查结果。
#[derive(Debug, Default)]
pub struct AstFileReport {
    /// 归一化为绝对 `crate::...` 段列表的模块引用路径集合（不含 `crate` 前缀）。
    pub resolved_crate_paths: BTreeSet<Vec<String>>,
    /// 发现的内联测试模块名列表（如 `#[cfg(test)] mod tests { ... }`）。
    pub inline_test_mods: Vec<String>,
    /// 是否包含生产代码中的 `unsafe` 构造。
    pub has_unsafe: bool,
    /// 发现的 `#[allow(...)]` 属性列表（记录被抑制的 lint 名称）。
    pub allow_attrs: Vec<String>,
    /// 发现的 `#[expect(...)]` 属性列表（记录被豁免的 lint 名称）。
    pub expect_attrs: Vec<String>,
    /// 模块顶层项形态摘要（用于检测薄重导出兼容壳）。
    pub module_shape: ModuleShape,
    /// 是否在生产代码中直接引用了 `os::unix::fs::symlink`。
    pub has_unix_symlink: bool,
    /// 是否在生产代码中引用了 `std::fs`。
    pub has_std_fs: bool,
    /// 在 `async` 上下文（且不在 `spawn_blocking` 闭包内）中直接调用的同步阻塞 I/O 路径集合。
    pub async_blocking_io: BTreeSet<String>,
    /// 生产代码中 `.detach()` 无参方法调用的总次数。
    pub detach_call_count: usize,
    /// 在 `.listener(...)` 闭包直接作用域内（不越过嵌套 `async` 块）调用 `.entity()` 的次数。
    pub listener_entity_calls: usize,
}

/// 解析单个 Rust 源文件并提取 AST 静态检查信息。
pub fn inspect_rust_source(
    source: &str,
    current_module_path: &[String],
) -> Result<AstFileReport, String> {
    let syntax_tree = syn::parse_file(source).map_err(|err| format!("syn 解析失败：{err}"))?;
    let mut visitor = AstVisitor {
        module_stack: current_module_path.to_vec(),
        in_async_context: false,
        in_listener_direct_scope: false,
        std_fs_aliases: HashSet::new(),
        std_fs_items: HashSet::new(),
        rusqlite_aliases: HashSet::new(),
        rusqlite_items: HashSet::new(),
        report: AstFileReport::default(),
    };
    visitor.prescan_top_level_items(&syntax_tree);
    visitor.visit_file(&syntax_tree);
    Ok(visitor.report)
}

struct AstVisitor {
    module_stack: Vec<String>,
    in_async_context: bool,
    in_listener_direct_scope: bool,
    std_fs_aliases: HashSet<String>,
    std_fs_items: HashSet<String>,
    rusqlite_aliases: HashSet<String>,
    rusqlite_items: HashSet<String>,
    report: AstFileReport,
}

impl AstVisitor {
    fn is_cfg_test(attrs: &[Attribute]) -> bool {
        attrs.iter().any(|attr| {
            if !attr.path().is_ident("cfg") {
                return false;
            }
            let Meta::List(list) = &attr.meta else {
                return false;
            };
            let tokens = list.tokens.to_string();
            tokens == "test"
                || tokens
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .any(|tok| tok == "test")
        })
    }

    /// 预扫描文件顶层项：判断自有定义项存在性，并预先收集文件级 `use` 别名供后续 `async` 阻塞 I/O 检测使用。
    fn prescan_top_level_items(&mut self, file: &SynFile) {
        for item in &file.items {
            if Self::item_is_cfg_test(item) {
                continue;
            }
            match item {
                Item::Use(item_use) => {
                    if !matches!(item_use.vis, Visibility::Inherited) {
                        self.report.module_shape.has_pub_use = true;
                    }
                    let mut prefix = Vec::new();
                    self.collect_use_imports(&item_use.tree, &mut prefix);
                }
                Item::Fn(_)
                | Item::Struct(_)
                | Item::Enum(_)
                | Item::Trait(_)
                | Item::TraitAlias(_)
                | Item::Impl(_)
                | Item::Const(_)
                | Item::Static(_)
                | Item::Type(_)
                | Item::Mod(_)
                | Item::Macro(_)
                | Item::Union(_)
                | Item::ForeignMod(_) => {
                    self.report.module_shape.has_own_definition = true;
                }
                _ => {}
            }
        }
    }

    fn item_is_cfg_test(item: &Item) -> bool {
        let attrs: &[Attribute] = match item {
            Item::Const(i) => &i.attrs,
            Item::Enum(i) => &i.attrs,
            Item::ExternCrate(i) => &i.attrs,
            Item::Fn(i) => &i.attrs,
            Item::ForeignMod(i) => &i.attrs,
            Item::Impl(i) => &i.attrs,
            Item::Macro(i) => &i.attrs,
            Item::Mod(i) => &i.attrs,
            Item::Static(i) => &i.attrs,
            Item::Struct(i) => &i.attrs,
            Item::Trait(i) => &i.attrs,
            Item::TraitAlias(i) => &i.attrs,
            Item::Type(i) => &i.attrs,
            Item::Union(i) => &i.attrs,
            Item::Use(i) => &i.attrs,
            _ => return false,
        };
        Self::is_cfg_test(attrs)
    }

    fn record_path_segments(&mut self, raw_segments: &[String]) {
        if let Some(resolved) = resolve_to_crate_path(&self.module_stack, raw_segments)
            && !resolved.is_empty()
        {
            self.report.resolved_crate_paths.insert(resolved);
        }
    }

    fn check_forbidden_segments(&mut self, segments: &[String]) {
        if contains_unix_symlink(segments) {
            self.report.has_unix_symlink = true;
        }
        if is_std_fs_path(segments) {
            self.report.has_std_fs = true;
        }
    }

    /// 收集 `use` 语句引入的 `std::fs` / `rusqlite` 模块别名与项名（不含 `#[cfg(test)]`）。
    fn collect_use_imports(&mut self, tree: &UseTree, prefix: &mut Vec<String>) {
        match tree {
            UseTree::Path(p) => {
                prefix.push(p.ident.to_string());
                self.collect_use_imports(&p.tree, prefix);
                prefix.pop();
            }
            UseTree::Name(n) => {
                let name = n.ident.to_string();
                if name == "self" {
                    self.register_use_leaf(prefix, prefix.last().cloned());
                } else {
                    prefix.push(name.clone());
                    self.register_use_leaf(prefix, Some(name));
                    prefix.pop();
                }
            }
            UseTree::Rename(r) => {
                let orig = r.ident.to_string();
                let alias = r.rename.to_string();
                if orig == "self" {
                    self.register_use_leaf(prefix, Some(alias));
                } else {
                    prefix.push(orig);
                    self.register_use_leaf(prefix, Some(alias));
                    prefix.pop();
                }
            }
            UseTree::Glob(_) => {
                self.check_forbidden_segments(prefix);
            }
            UseTree::Group(g) => {
                for item in &g.items {
                    self.collect_use_imports(item, prefix);
                }
            }
        }
    }

    fn register_use_leaf(&mut self, full_path: &[String], local_name: Option<String>) {
        self.check_forbidden_segments(full_path);

        let Some(local) = local_name else {
            return;
        };
        if local == "_" {
            return;
        }

        if full_path == ["std", "fs"] {
            self.std_fs_aliases.insert(local);
        } else if full_path.len() >= 3 && full_path[0] == "std" && full_path[1] == "fs" {
            self.std_fs_items.insert(local);
        } else if full_path == ["rusqlite"] {
            self.rusqlite_aliases.insert(local);
        } else if full_path.len() >= 2 && full_path[0] == "rusqlite" {
            self.rusqlite_items.insert(local);
        }
    }

    fn collect_use_tree(&mut self, tree: &UseTree, prefix: &mut Vec<String>) {
        match tree {
            UseTree::Path(p) => {
                prefix.push(p.ident.to_string());
                self.collect_use_tree(&p.tree, prefix);
                prefix.pop();
            }
            UseTree::Name(n) => {
                prefix.push(n.ident.to_string());
                self.record_path_segments(prefix);
                self.check_forbidden_segments(prefix);
                prefix.pop();
            }
            UseTree::Rename(r) => {
                prefix.push(r.ident.to_string());
                self.record_path_segments(prefix);
                self.check_forbidden_segments(prefix);
                prefix.pop();
            }
            UseTree::Glob(_) => {
                self.record_path_segments(prefix);
                self.check_forbidden_segments(prefix);
            }
            UseTree::Group(g) => {
                for item in &g.items {
                    self.collect_use_tree(item, prefix);
                }
            }
        }
    }

    fn record_syn_path(&mut self, path: &SynPath, check_async_io: bool) {
        let segments: Vec<String> = path
            .segments
            .iter()
            .map(|seg| seg.ident.to_string())
            .collect();
        if path.leading_colon.is_none() {
            self.record_path_segments(&segments);
        }
        self.check_forbidden_segments(&segments);

        if check_async_io && self.in_async_context {
            self.check_async_blocking_io(&segments);
        }
    }

    fn check_async_blocking_io(&mut self, segments: &[String]) {
        if segments.is_empty() {
            return;
        }
        let joined = segments.join("::");
        // 直接路径：std::fs::* 或 rusqlite::*
        if (segments.len() >= 3 && segments[0] == "std" && segments[1] == "fs")
            || (segments.len() >= 2 && segments[0] == "rusqlite")
        {
            self.report.async_blocking_io.insert(joined);
            return;
        }
        // 通过 `use std::fs` / `use std::fs as ...` 引入后的 `fs::*`
        if segments.len() >= 2
            && (self.std_fs_aliases.contains(&segments[0])
                || self.rusqlite_aliases.contains(&segments[0]))
        {
            self.report.async_blocking_io.insert(joined);
            return;
        }
        // 通过 `use std::fs::read_to_string` / `use rusqlite::Connection` 等直接导入项的调用
        if self.std_fs_items.contains(&segments[0]) || self.rusqlite_items.contains(&segments[0]) {
            self.report.async_blocking_io.insert(joined);
        }
    }
}

impl<'ast> Visit<'ast> for AstVisitor {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        let is_test = Self::is_cfg_test(&node.attrs);
        if is_test {
            if node.content.is_some() {
                self.report.inline_test_mods.push(node.ident.to_string());
            }
            // 跳过 #[cfg(test)] 项，不将其测试依赖混入生产 DAG 与统计
            return;
        }
        self.module_stack.push(node.ident.to_string());
        visit::visit_item_mod(self, node);
        self.module_stack.pop();
    }

    fn visit_item_use(&mut self, node: &'ast ItemUse) {
        if Self::is_cfg_test(&node.attrs) {
            return;
        }
        let mut prefix = Vec::new();
        self.collect_use_tree(&node.tree, &mut prefix);
        let mut import_prefix = Vec::new();
        self.collect_use_imports(&node.tree, &mut import_prefix);
        visit::visit_item_use(self, node);
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        if Self::is_cfg_test(&node.attrs) {
            return;
        }
        if node.sig.unsafety.is_some() {
            self.report.has_unsafe = true;
        }
        let prev_async = self.in_async_context;
        let prev_listener = self.in_listener_direct_scope;
        if node.sig.asyncness.is_some() {
            self.in_async_context = true;
        }
        self.in_listener_direct_scope = false;
        visit::visit_item_fn(self, node);
        self.in_async_context = prev_async;
        self.in_listener_direct_scope = prev_listener;
    }

    fn visit_impl_item_fn(&mut self, node: &'ast ImplItemFn) {
        if Self::is_cfg_test(&node.attrs) {
            return;
        }
        if node.sig.unsafety.is_some() {
            self.report.has_unsafe = true;
        }
        let prev_async = self.in_async_context;
        let prev_listener = self.in_listener_direct_scope;
        if node.sig.asyncness.is_some() {
            self.in_async_context = true;
        }
        self.in_listener_direct_scope = false;
        visit::visit_impl_item_fn(self, node);
        self.in_async_context = prev_async;
        self.in_listener_direct_scope = prev_listener;
    }

    fn visit_trait_item_fn(&mut self, node: &'ast TraitItemFn) {
        if Self::is_cfg_test(&node.attrs) {
            return;
        }
        if node.sig.unsafety.is_some() {
            self.report.has_unsafe = true;
        }
        let prev_async = self.in_async_context;
        let prev_listener = self.in_listener_direct_scope;
        if node.sig.asyncness.is_some() {
            self.in_async_context = true;
        }
        self.in_listener_direct_scope = false;
        visit::visit_trait_item_fn(self, node);
        self.in_async_context = prev_async;
        self.in_listener_direct_scope = prev_listener;
    }

    fn visit_expr_async(&mut self, node: &'ast ExprAsync) {
        let prev_async = self.in_async_context;
        let prev_listener = self.in_listener_direct_scope;
        self.in_async_context = true;
        self.in_listener_direct_scope = false;
        visit::visit_expr_async(self, node);
        self.in_async_context = prev_async;
        self.in_listener_direct_scope = prev_listener;
    }

    fn visit_expr_closure(&mut self, node: &'ast ExprClosure) {
        if node.asyncness.is_some() {
            let prev_listener = self.in_listener_direct_scope;
            self.in_listener_direct_scope = false;
            visit::visit_expr_closure(self, node);
            self.in_listener_direct_scope = prev_listener;
        } else {
            visit::visit_expr_closure(self, node);
        }
    }

    fn visit_expr_call(&mut self, node: &'ast ExprCall) {
        let is_spawn_blocking = is_spawn_blocking_call(&node.func);
        self.visit_expr(&node.func);
        let prev_async = self.in_async_context;
        if is_spawn_blocking {
            self.in_async_context = false;
        }
        for arg in &node.args {
            self.visit_expr(arg);
        }
        self.in_async_context = prev_async;
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        if node.method == "detach" && node.args.is_empty() {
            self.report.detach_call_count += 1;
        }
        if self.in_listener_direct_scope && node.method == "entity" && node.args.is_empty() {
            self.report.listener_entity_calls += 1;
        }
        let is_spawn_blocking = node.method == "spawn_blocking";
        let is_listener = node.method == "listener";
        self.visit_expr(&node.receiver);
        let prev_async = self.in_async_context;
        if is_spawn_blocking {
            self.in_async_context = false;
        }
        for arg in &node.args {
            if is_listener
                && let Expr::Closure(closure) = arg
                && closure.asyncness.is_none()
            {
                let prev_listener = self.in_listener_direct_scope;
                self.in_listener_direct_scope = true;
                visit::visit_expr_closure(self, closure);
                self.in_listener_direct_scope = prev_listener;
            } else {
                self.visit_expr(arg);
            }
        }
        self.in_async_context = prev_async;
    }

    fn visit_item_impl(&mut self, node: &'ast ItemImpl) {
        if Self::is_cfg_test(&node.attrs) {
            return;
        }
        if node.unsafety.is_some() {
            self.report.has_unsafe = true;
        }
        visit::visit_item_impl(self, node);
    }

    fn visit_item_trait(&mut self, node: &'ast ItemTrait) {
        if Self::is_cfg_test(&node.attrs) {
            return;
        }
        if node.unsafety.is_some() {
            self.report.has_unsafe = true;
        }
        visit::visit_item_trait(self, node);
    }

    fn visit_foreign_item_fn(&mut self, node: &'ast ForeignItemFn) {
        if Self::is_cfg_test(&node.attrs) {
            return;
        }
        self.report.has_unsafe = true;
        visit::visit_foreign_item_fn(self, node);
    }

    fn visit_expr_unsafe(&mut self, node: &'ast ExprUnsafe) {
        self.report.has_unsafe = true;
        visit::visit_expr_unsafe(self, node);
    }

    fn visit_expr_path(&mut self, node: &'ast ExprPath) {
        if node.qself.is_none() {
            self.record_syn_path(&node.path, true);
        }
        visit::visit_expr_path(self, node);
    }

    fn visit_type_path(&mut self, node: &'ast TypePath) {
        if node.qself.is_none() {
            self.record_syn_path(&node.path, false);
        }
        visit::visit_type_path(self, node);
    }

    fn visit_attribute(&mut self, node: &'ast Attribute) {
        if node.path().is_ident("allow") {
            let text = match &node.meta {
                Meta::List(list) => list.tokens.to_string(),
                _ => String::new(),
            };
            self.report.allow_attrs.push(text);
        } else if node.path().is_ident("expect") {
            let text = match &node.meta {
                Meta::List(list) => list.tokens.to_string(),
                _ => String::new(),
            };
            self.report.expect_attrs.push(text);
        }
    }
}

/// 判断调用表达式的目标函数名末段是否为 `spawn_blocking`。
fn is_spawn_blocking_call(func: &Expr) -> bool {
    if let Expr::Path(expr_path) = func {
        return expr_path
            .path
            .segments
            .last()
            .is_some_and(|seg| seg.ident == "spawn_blocking");
    }
    false
}

/// 判断路径段是否包含连续的 `os::unix::fs::symlink`。
fn contains_unix_symlink(segments: &[String]) -> bool {
    segments
        .windows(4)
        .any(|w| w[0] == "os" && w[1] == "unix" && w[2] == "fs" && w[3] == "symlink")
}

/// 判断路径段是否引用了 `std::fs`。
fn is_std_fs_path(segments: &[String]) -> bool {
    segments.len() >= 2 && segments[0] == "std" && segments[1] == "fs"
}

/// 将 `crate::...`、`super::...` 或 `self::...` 路径归一化为绝对 `crate` 内模块路径段。
fn resolve_to_crate_path(current_module: &[String], segments: &[String]) -> Option<Vec<String>> {
    let first = segments.first()?.as_str();
    match first {
        "crate" => Some(segments[1..].to_vec()),
        "self" => {
            let mut out = current_module.to_vec();
            out.extend_from_slice(&segments[1..]);
            Some(out)
        }
        "super" => {
            let mut out = current_module.to_vec();
            let mut idx = 0;
            while segments.get(idx).map(String::as_str) == Some("super") {
                out.pop();
                idx += 1;
            }
            out.extend_from_slice(&segments[idx..]);
            Some(out)
        }
        _ => None,
    }
}
