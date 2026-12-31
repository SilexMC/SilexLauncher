//! 基于 `syn` 的 Rust AST 静态分析器。
//!
//! 精确提取：
//! - 所有生产代码中的 `crate::...` / `super::...` / `self::...` 模块引用路径（包含 `use` 分组树、表达式路径与类型路径）
//! - 生产文件中的内联 `#[cfg(test)] mod ... { ... }` 测试块
//! - 生产代码中的 `unsafe` 块/函数/trait/impl
//! - 生产代码中的 `#[allow(...)]` 属性（防绕过门禁）

use std::collections::BTreeSet;

use syn::visit::{self, Visit};
use syn::{
    Attribute, ExprPath, ExprUnsafe, ForeignItemFn, ItemFn, ItemImpl, ItemMod, ItemTrait, ItemUse,
    Meta, Path as SynPath, TypePath, UseTree,
};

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
}

/// 解析单个 Rust 源文件并提取 AST 静态检查信息。
pub fn inspect_rust_source(
    source: &str,
    current_module_path: &[String],
) -> Result<AstFileReport, String> {
    let syntax_tree = syn::parse_file(source).map_err(|err| format!("syn 解析失败：{err}"))?;
    let mut visitor = AstVisitor {
        module_stack: current_module_path.to_vec(),
        report: AstFileReport::default(),
    };
    visitor.visit_file(&syntax_tree);
    Ok(visitor.report)
}

struct AstVisitor {
    module_stack: Vec<String>,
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

    fn record_path_segments(&mut self, raw_segments: &[String]) {
        if let Some(resolved) = resolve_to_crate_path(&self.module_stack, raw_segments)
            && !resolved.is_empty()
        {
            self.report.resolved_crate_paths.insert(resolved);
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
                prefix.pop();
            }
            UseTree::Rename(r) => {
                prefix.push(r.ident.to_string());
                self.record_path_segments(prefix);
                prefix.pop();
            }
            UseTree::Glob(_) => {
                self.record_path_segments(prefix);
            }
            UseTree::Group(g) => {
                for item in &g.items {
                    self.collect_use_tree(item, prefix);
                }
            }
        }
    }

    fn record_syn_path(&mut self, path: &SynPath) {
        if path.leading_colon.is_some() {
            return;
        }
        let segments: Vec<String> = path
            .segments
            .iter()
            .map(|seg| seg.ident.to_string())
            .collect();
        self.record_path_segments(&segments);
    }
}

impl<'ast> Visit<'ast> for AstVisitor {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        let is_test = Self::is_cfg_test(&node.attrs);
        if is_test {
            if node.content.is_some() {
                self.report.inline_test_mods.push(node.ident.to_string());
            }
            // 跳过 #[cfg(test)] 项，不将其测试依赖混入生产 DAG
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
        if node.leading_colon.is_none() {
            let mut prefix = Vec::new();
            self.collect_use_tree(&node.tree, &mut prefix);
        }
        visit::visit_item_use(self, node);
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        if Self::is_cfg_test(&node.attrs) {
            return;
        }
        if node.sig.unsafety.is_some() {
            self.report.has_unsafe = true;
        }
        visit::visit_item_fn(self, node);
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
            self.record_syn_path(&node.path);
        }
        visit::visit_expr_path(self, node);
    }

    fn visit_type_path(&mut self, node: &'ast TypePath) {
        if node.qself.is_none() {
            self.record_syn_path(&node.path);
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
