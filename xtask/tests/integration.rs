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

#[test]
fn suggests_doc_updates_only_for_unsynced_domains() {
    let hints = xtask::suggest_doc_updates(&[
        "crates/silex-core/src/auth/microsoft.rs",
        "crates/silex-app/src/shell/tray_windows.rs",
        "docs/reference/specs/ui-design.md",
    ]);

    assert_eq!(hints.len(), 1);
    assert_eq!(
        hints[0].doc_path,
        "docs/reference/specs/auth-and-keyring.md"
    );
    assert_eq!(
        hints[0].matched_files,
        vec!["crates/silex-core/src/auth/microsoft.rs".to_owned()]
    );
}

#[test]
fn validates_commit_message_format_and_rejects_emoji() {
    let ok = xtask::check_commit_message("feat(ci): 新增跨平台编译早探针\n\n详细说明");
    assert!(ok.is_ok(), "unexpected violations: {:?}", ok.violations);

    let merge = xtask::check_commit_message("Merge pull request #42 from SilexMC/feat");
    assert!(merge.is_ok());

    let bad_fmt = xtask::check_commit_message("update workflow");
    assert!(!bad_fmt.is_ok());

    let with_emoji = format!("feat(ci): 加速流水线 {}", '\u{1F680}');
    let bad_emoji = xtask::check_commit_message(&with_emoji);
    assert!(!bad_emoji.is_ok());
    assert!(
        bad_emoji
            .violations
            .iter()
            .any(|v| v.contains("Emoji") && v.contains("U+1F680"))
    );
}
