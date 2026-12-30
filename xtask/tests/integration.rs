//! `xtask` AST 静态分析器单元测试。

use xtask::inspect_rust_source;

#[test]
fn resolves_grouped_use_super_and_inline_paths() {
    let src = r#"
        use crate::features::{accounts, wardrobe::sync};
        use super::instances::core::store;

        fn demo() {
            let _ = crate::app::state::AppState::new();
            let _ = super::session::launch::start();
        }
    "#;
    let current = vec!["features".to_owned(), "home".to_owned()];
    let report = inspect_rust_source(src, &current).expect("valid rust");

    assert!(
        report
            .resolved_crate_paths
            .contains(&vec!["features".into(), "accounts".into()])
    );
    assert!(report.resolved_crate_paths.contains(&vec![
        "features".into(),
        "wardrobe".into(),
        "sync".into()
    ]));
    assert!(report.resolved_crate_paths.contains(&vec![
        "features".into(),
        "instances".into(),
        "core".into(),
        "store".into()
    ]));
    assert!(report.resolved_crate_paths.contains(&vec![
        "features".into(),
        "session".into(),
        "launch".into(),
        "start".into()
    ]));
    assert!(report.resolved_crate_paths.contains(&vec![
        "app".into(),
        "state".into(),
        "AppState".into(),
        "new".into()
    ]));
}

#[test]
fn detects_inline_cfg_test_mod_and_skips_external_path_test_mod() {
    let src_inline = r#"
        #[cfg(test)]
        mod tests {
            use crate::shell::tray;
        }
    "#;
    let report = inspect_rust_source(src_inline, &["infra".into()]).expect("valid rust");
    assert_eq!(report.inline_test_mods, vec!["tests".to_owned()]);
    assert!(report.resolved_crate_paths.is_empty());

    let src_external = r#"
        #[cfg(test)]
        #[path = "../../tests/unit/foo.rs"]
        mod tests;
    "#;
    let report_ext = inspect_rust_source(src_external, &["infra".into()]).expect("valid rust");
    assert!(report_ext.inline_test_mods.is_empty());
}

#[test]
fn detects_unsafe_and_allow_only_in_ast_not_comments() {
    let safe_src = r#"
        // unsafe { #[allow(dead_code)] }
        const NOTE: &str = "unsafe #[allow(clippy::all)]";
    "#;
    let safe_report = inspect_rust_source(safe_src, &["ui".into()]).expect("valid rust");
    assert!(!safe_report.has_unsafe);
    assert!(safe_report.allow_attrs.is_empty());

    let bad_src = r#"
        #[allow(dead_code)]
        fn sneaky() {
            unsafe {}
        }
    "#;
    let bad_report = inspect_rust_source(bad_src, &["ui".into()]).expect("valid rust");
    assert!(bad_report.has_unsafe);
    assert_eq!(bad_report.allow_attrs, vec!["dead_code".to_owned()]);
}
