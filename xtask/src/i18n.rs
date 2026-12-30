//! 7 语种国际化资源（`crates/silex-app/locales/*.yml`）键集合与占位符一致性校验。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::CheckReport;
use crate::fs_walk::rel_slash;

/// 基准语种文件名。
const BASE_LOCALE_FILE: &str = "zh-CN.yml";

/// 校验所有语言文件与基准语言文件的键集合和 `%{var}` 占位符完全对齐。
pub(crate) fn check_locales(repo_root: &Path) -> CheckReport {
    let mut report = CheckReport::default();
    let locales_dir = repo_root.join("crates/silex-app/locales");
    let entries = match fs::read_dir(&locales_dir) {
        Ok(e) => e,
        Err(err) => {
            report.push(format!(
                "读取国际化目录失败 {}：{err}",
                rel_slash(repo_root, &locales_dir)
            ));
            return report;
        }
    };

    let mut locale_maps: BTreeMap<String, BTreeMap<String, BTreeSet<String>>> = BTreeMap::new();
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(err) => {
                report.push(format!("遍历国际化目录项失败：{err}"));
                continue;
            }
        };
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "yml") {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let content = match fs::read_to_string(&path) {
            Ok(c) => c,
            Err(err) => {
                report.push(format!("读取 {} 失败：{err}", rel_slash(repo_root, &path)));
                continue;
            }
        };
        let parsed = parse_locale_yaml(&content, name, &mut report);
        locale_maps.insert(name.to_owned(), parsed);
    }

    let Some(base_map) = locale_maps.get(BASE_LOCALE_FILE) else {
        report.push(format!("缺少基准语言文件：{BASE_LOCALE_FILE}"));
        return report;
    };

    for (file_name, map) in &locale_maps {
        if file_name == BASE_LOCALE_FILE {
            continue;
        }
        for (key, base_placeholders) in base_map {
            match map.get(key) {
                None => report.push(format!(
                    "[i18n] {file_name} 缺少翻译键 `{key}`（基准：{BASE_LOCALE_FILE}）"
                )),
                Some(actual_placeholders) if actual_placeholders != base_placeholders => {
                    report.push(format!(
                        "[i18n] {file_name} 键 `{key}` 占位符不一致：期望 {:?}，实际 {:?}",
                        base_placeholders, actual_placeholders
                    ));
                }
                Some(_) => {}
            }
        }
        for key in map.keys() {
            if !base_map.contains_key(key) {
                report.push(format!(
                    "[i18n] {file_name} 存在多余翻译键 `{key}`（基准 {BASE_LOCALE_FILE} 中不存在）"
                ));
            }
        }
    }

    report
}

/// 轻量缩进 YAML 解析器：提取 `dot.path -> %{var}` 占位符集合。
fn parse_locale_yaml(
    content: &str,
    file_name: &str,
    report: &mut CheckReport,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut keys = BTreeMap::new();
    let mut stack: Vec<(usize, String)> = Vec::new();

    for (line_idx, raw_line) in content.lines().enumerate() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw_line.bytes().take_while(|&b| b == b' ').count();
        let Some((raw_key, raw_val)) = trimmed.split_once(':') else {
            continue;
        };
        let key = raw_key.trim().trim_matches('"').trim_matches('\'');
        if key == "_version" && indent == 0 {
            continue;
        }

        while stack
            .last()
            .is_some_and(|(prev_indent, _)| *prev_indent >= indent)
        {
            stack.pop();
        }
        stack.push((indent, key.to_owned()));

        let val = raw_val.trim();
        if !val.is_empty() && !val.starts_with('#') {
            let full_key = stack
                .iter()
                .map(|(_, seg)| seg.as_str())
                .collect::<Vec<_>>()
                .join(".");
            let placeholders = extract_placeholders(val);
            if keys.insert(full_key.clone(), placeholders).is_some() {
                report.push(format!(
                    "[i18n] {file_name}:{} 存在重复键 `{full_key}`",
                    line_idx + 1
                ));
            }
        }
    }

    keys
}

/// 提取字符串中的 `%{name}` 占位符集合。
fn extract_placeholders(value: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let bytes = value.as_bytes();
    let mut i = 0;
    while i + 2 < bytes.len() {
        if bytes[i] == b'%'
            && bytes[i + 1] == b'{'
            && let Some(end_offset) = value[i + 2..].find('}')
        {
            let name = &value[i + 2..i + 2 + end_offset];
            if !name.is_empty() {
                out.insert(name.to_owned());
            }
            i += 2 + end_offset + 1;
            continue;
        }
        i += 1;
    }
    out
}
