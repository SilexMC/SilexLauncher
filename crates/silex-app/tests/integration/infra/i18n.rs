//! 多语言国际化字典（`crates/silex-app/locales/*.yml`）键集对称性与语言切换测试。

use std::collections::BTreeSet;

use silex_app::test_support::infra::AppLocale;
use silex_app::test_support::ui::AccentId;

/// 解析 2 空格缩进的嵌套 YAML 语言包，提取全部叶子键路径（排除 `_version` 元键）。
pub(crate) fn parse_locale_leaf_keys(yaml: &str) -> (BTreeSet<String>, Vec<String>) {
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
fn locale_toggle_switches_between_zh_and_en() {
    assert_eq!(AppLocale::ZhCn.code(), "zh-CN");
    assert_eq!(AppLocale::EnUs.code(), "en-US");
    assert_eq!(AppLocale::ZhCn.toggled(), AppLocale::EnUs);
    assert_eq!(AppLocale::EnUs.toggled(), AppLocale::ZhCn);
}

#[test]
fn zh_cn_and_en_us_locales_have_identical_keys_and_non_empty_values() {
    let locales: &[(&str, &str)] = &[
        ("zh-CN", include_str!("../../../locales/zh-CN.yml")),
        ("zh-TW", include_str!("../../../locales/zh-TW.yml")),
        ("en-US", include_str!("../../../locales/en-US.yml")),
        ("ja-JP", include_str!("../../../locales/ja-JP.yml")),
        ("ru-RU", include_str!("../../../locales/ru-RU.yml")),
        ("es-ES", include_str!("../../../locales/es-ES.yml")),
        ("pt-BR", include_str!("../../../locales/pt-BR.yml")),
    ];

    let (base_keys, base_empty) = parse_locale_leaf_keys(locales[0].1);
    assert!(base_empty.is_empty(), "empty zh-CN values: {base_empty:?}");
    assert!(!base_keys.is_empty());

    for (code, yaml) in &locales[1..] {
        let (keys, empty) = parse_locale_leaf_keys(yaml);
        assert!(empty.is_empty(), "empty {code} values: {empty:?}");
        let only_in_base: Vec<&String> = base_keys.difference(&keys).collect();
        let only_in_locale: Vec<&String> = keys.difference(&base_keys).collect();
        assert!(
            only_in_base.is_empty() && only_in_locale.is_empty(),
            "locale key mismatch for {code}: missing={only_in_base:?}, extra={only_in_locale:?}"
        );
    }

    for accent in AccentId::all() {
        assert!(
            base_keys.contains(accent.i18n_key()),
            "missing accent i18n key: {}",
            accent.i18n_key()
        );
    }
}
