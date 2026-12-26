//! 双语国际化字典（`zh-CN.yml` / `en-US.yml`）键集对称性与非空单元测试。

use std::collections::BTreeSet;

use crate::theme::AccentId;

/// 解析 2 空格缩进的嵌套 YAML 语言包，提取全部叶子键路径（排除 `_version` 元键）。
pub(super) fn parse_locale_leaf_keys(yaml: &str) -> (BTreeSet<String>, Vec<String>) {
    let mut keys = BTreeSet::new();
    let mut empty_values = Vec::new();
    let mut stack: Vec<(usize, String)> = Vec::new();

    for raw_line in yaml.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw_line.len() - raw_line.trim_start_matches(' ').len();
        let Some((key_part, value_part)) = trimmed.split_once(':') else {
            continue;
        };
        let key = key_part.trim();
        if key == "_version" {
            continue;
        }
        let value = value_part.trim();

        while stack.last().is_some_and(|(level, _)| *level >= indent) {
            stack.pop();
        }

        if value.is_empty() {
            stack.push((indent, key.to_owned()));
        } else {
            let mut full_key = String::new();
            for (_, segment) in &stack {
                full_key.push_str(segment);
                full_key.push('.');
            }
            full_key.push_str(key);

            let unquoted = value.trim_matches('"').trim_matches('\'').trim();
            if unquoted.is_empty() {
                empty_values.push(full_key.clone());
            }
            assert!(
                keys.insert(full_key.clone()),
                "duplicate locale key detected: {full_key}"
            );
        }
    }

    (keys, empty_values)
}

#[test]
fn zh_cn_and_en_us_locales_have_identical_keys_and_non_empty_values() {
    let zh_yaml = include_str!("../../locales/zh-CN.yml");
    let en_yaml = include_str!("../../locales/en-US.yml");

    let (zh_keys, zh_empty) = parse_locale_leaf_keys(zh_yaml);
    let (en_keys, en_empty) = parse_locale_leaf_keys(en_yaml);

    assert!(zh_empty.is_empty(), "empty zh-CN values: {zh_empty:?}");
    assert!(en_empty.is_empty(), "empty en-US values: {en_empty:?}");
    assert!(!zh_keys.is_empty());

    let only_in_zh: Vec<&String> = zh_keys.difference(&en_keys).collect();
    let only_in_en: Vec<&String> = en_keys.difference(&zh_keys).collect();
    assert!(
        only_in_zh.is_empty() && only_in_en.is_empty(),
        "locale key mismatch: only_in_zh={only_in_zh:?}, only_in_en={only_in_en:?}"
    );

    for accent in AccentId::all() {
        assert!(
            zh_keys.contains(accent.i18n_key()),
            "missing accent i18n key: {}",
            accent.i18n_key()
        );
    }
}
