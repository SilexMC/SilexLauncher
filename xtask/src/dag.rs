//! Crate 级依赖边界与 Crate 内部模块严格单向 DAG 校验。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::CheckReport;
use crate::ast_check::inspect_rust_source;
use crate::fs_walk::{collect_files, file_to_module_path, rel_slash};
use crate::rules::{CRATE_DEP_BANS, MODULE_DAG_RULES, ModuleDagRule};

/// 运行 4-Crate 依赖禁令 + 全仓模块单向 DAG 校验。
pub(crate) fn check_workspace_and_module_dags(repo_root: &Path) -> CheckReport {
    let mut report = CheckReport::default();
    check_crate_dep_bans(repo_root, &mut report);
    for rule in MODULE_DAG_RULES {
        check_module_dag_rule(repo_root, rule, &mut report);
    }
    report
}

fn check_crate_dep_bans(repo_root: &Path, report: &mut CheckReport) {
    for ban in CRATE_DEP_BANS {
        let manifest_path = repo_root
            .join("crates")
            .join(ban.crate_name)
            .join("Cargo.toml");
        let content = match fs::read_to_string(&manifest_path) {
            Ok(c) => c,
            Err(err) => {
                report.push(format!(
                    "读取 {} 失败：{err}",
                    rel_slash(repo_root, &manifest_path)
                ));
                continue;
            }
        };
        let value: toml::Value = match toml::from_str(&content) {
            Ok(v) => v,
            Err(err) => {
                report.push(format!(
                    "解析 {} 失败：{err}",
                    rel_slash(repo_root, &manifest_path)
                ));
                continue;
            }
        };

        let deps = extract_manifest_dependencies(&value);
        for dep in deps {
            for pattern in ban.forbidden_deps {
                if matches_dep_pattern(&dep, pattern) {
                    report.push(format!(
                        "Crate 依赖边界违规：{} 禁止依赖 `{}`（命中规则 `{}`）",
                        ban.crate_name, dep, pattern
                    ));
                }
            }
        }
    }
}

fn extract_manifest_dependencies(value: &toml::Value) -> BTreeSet<String> {
    let mut deps = BTreeSet::new();
    if let Some(table) = value.get("dependencies").and_then(toml::Value::as_table) {
        deps.extend(table.keys().cloned());
    }
    if let Some(targets) = value.get("target").and_then(toml::Value::as_table) {
        for target_cfg in targets.values() {
            if let Some(table) = target_cfg
                .get("dependencies")
                .and_then(toml::Value::as_table)
            {
                deps.extend(table.keys().cloned());
            }
        }
    }
    deps
}

fn matches_dep_pattern(dep: &str, pattern: &str) -> bool {
    if let Some(prefix) = pattern.strip_suffix('*') {
        dep.starts_with(prefix)
    } else {
        dep == pattern
    }
}

fn check_module_dag_rule(repo_root: &Path, rule: &ModuleDagRule, report: &mut CheckReport) {
    let src_dir = repo_root.join(rule.crate_src_dir);
    let files = match collect_files(&src_dir) {
        Ok(f) => f,
        Err(err) => {
            report.push(err);
            return;
        }
    };

    let allowed_map: BTreeMap<&str, BTreeSet<&str>> = rule
        .allowed_edges
        .iter()
        .map(|(src, dsts)| (*src, dsts.iter().copied().collect()))
        .collect();

    let mut adj: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let prefix_len = rule.scope_prefix.len();

    for path in files {
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let mod_path = file_to_module_path(&src_dir, &path);
        if mod_path.len() <= prefix_len {
            continue;
        }
        if !matches_prefix(&mod_path, rule.scope_prefix) {
            continue;
        }

        let src_node = mod_path[prefix_len].clone();
        let rel = rel_slash(repo_root, &path);

        if !allowed_map.contains_key(src_node.as_str()) {
            report.push(format!(
                "[{}] 发现未在 DAG 白名单登记的模块 `{}`（文件：{}），请先更新 xtask/src/rules.rs 与架构文档",
                rule.name, src_node, rel
            ));
            continue;
        }

        let content = match fs::read_to_string(&path) {
            Ok(c) => c,
            Err(err) => {
                report.push(format!("读取文件失败 {rel}：{err}"));
                continue;
            }
        };

        let ast = match inspect_rust_source(&content, &mod_path) {
            Ok(a) => a,
            Err(err) => {
                report.push(format!("AST 解析失败 {rel}：{err}"));
                continue;
            }
        };

        let allowed_dsts = &allowed_map[src_node.as_str()];
        for target_path in ast.resolved_crate_paths {
            if target_path.len() <= prefix_len || !matches_prefix(&target_path, rule.scope_prefix) {
                continue;
            }
            let dst_node = &target_path[prefix_len];
            if dst_node == &src_node {
                continue;
            }
            // 仅校验属于本 DAG 作用域内的已登记同级模块
            if !allowed_map.contains_key(dst_node.as_str()) {
                continue;
            }
            adj.entry(src_node.clone())
                .or_default()
                .insert(dst_node.clone());
            if !allowed_dsts.contains(dst_node.as_str()) {
                report.push(format!(
                    "[{}] 非法跨层/逆向依赖：`{}` -> `{}`（文件：{}）",
                    rule.name, src_node, dst_node, rel
                ));
            }
        }
    }

    detect_cycles(rule.name, &adj, report);
}

fn matches_prefix(mod_path: &[String], prefix: &[&str]) -> bool {
    prefix
        .iter()
        .enumerate()
        .all(|(i, expected)| mod_path.get(i).map(String::as_str) == Some(*expected))
}

fn detect_cycles(
    rule_name: &str,
    adj: &BTreeMap<String, BTreeSet<String>>,
    report: &mut CheckReport,
) {
    // 0 = 未访问, 1 = 访问中, 2 = 已完成
    let mut color: BTreeMap<&str, u8> = BTreeMap::new();
    let mut stack: Vec<String> = Vec::new();
    let mut reported: BTreeSet<String> = BTreeSet::new();

    for node in adj.keys() {
        if color.get(node.as_str()).copied().unwrap_or(0) == 0 {
            dfs_cycle(
                rule_name,
                node,
                adj,
                &mut color,
                &mut stack,
                &mut reported,
                report,
            );
        }
    }
}

fn dfs_cycle<'a>(
    rule_name: &str,
    node: &'a str,
    adj: &'a BTreeMap<String, BTreeSet<String>>,
    color: &mut BTreeMap<&'a str, u8>,
    stack: &mut Vec<String>,
    reported: &mut BTreeSet<String>,
    report: &mut CheckReport,
) {
    color.insert(node, 1);
    stack.push(node.to_owned());

    if let Some(neighbors) = adj.get(node) {
        for next in neighbors {
            match color.get(next.as_str()).copied().unwrap_or(0) {
                1 => {
                    if let Some(pos) = stack.iter().position(|n| n == next) {
                        let mut cycle = stack[pos..].to_vec();
                        cycle.push(next.clone());
                        let sig = cycle.join(" -> ");
                        if reported.insert(sig.clone()) {
                            report.push(format!("[{rule_name}] 检测到循环依赖：{sig}"));
                        }
                    }
                }
                0 => dfs_cycle(rule_name, next, adj, color, stack, reported, report),
                _ => {}
            }
        }
    }

    stack.pop();
    color.insert(node, 2);
}
