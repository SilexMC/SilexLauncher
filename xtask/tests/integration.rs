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

#[test]
fn detects_thin_reexport_shell_vs_real_module() {
    // 反例：仅有 pub use 且无自有定义项 -> 命中薄重导出壳
    let thin_shell = r#"
        pub use crate::foo::bar::Baz;
        pub(crate) use crate::foo::qux;
    "#;
    let shell_report = inspect_rust_source(thin_shell, &["a".into()]).expect("valid rust");
    assert!(shell_report.module_shape.is_thin_reexport_shell());

    // 正例：含自有定义项（如 fn / struct / mod 等）-> 非薄壳
    let real_mod = r#"
        pub use crate::foo::bar::Baz;
        pub fn helper() -> usize { 1 }
    "#;
    let real_report = inspect_rust_source(real_mod, &["a".into()]).expect("valid rust");
    assert!(real_report.module_shape.has_pub_use);
    assert!(real_report.module_shape.has_own_definition);
    assert!(!real_report.module_shape.is_thin_reexport_shell());

    // 正例：仅有私有 use，无 pub use -> 非薄重导出壳
    let private_only = r#"
        use crate::foo::bar::Baz;
    "#;
    let priv_report = inspect_rust_source(private_only, &["a".into()]).expect("valid rust");
    assert!(!priv_report.module_shape.is_thin_reexport_shell());
}

#[test]
fn detects_unix_symlink_in_use_and_expr_paths() {
    // 反例 1：通过 use 引入
    let via_use = r#"
        use std::os::unix::fs::symlink;
        fn link() {}
    "#;
    assert!(
        inspect_rust_source(via_use, &["sys".into()])
            .expect("valid rust")
            .has_unix_symlink
    );

    // 反例 2：通过完整表达式路径调用
    let via_expr = r#"
        fn link() {
            let _ = std::os::unix::fs::symlink("a", "b");
        }
    "#;
    assert!(
        inspect_rust_source(via_expr, &["sys".into()])
            .expect("valid rust")
            .has_unix_symlink
    );

    // 正例：注释、字符串及 #[cfg(test)] 不误报
    let safe = r#"
        // std::os::unix::fs::symlink
        const DOC: &str = "std::os::unix::fs::symlink";
        #[cfg(test)]
        fn test_only() {
            let _ = std::os::unix::fs::symlink("a", "b");
        }
    "#;
    assert!(
        !inspect_rust_source(safe, &["sys".into()])
            .expect("valid rust")
            .has_unix_symlink
    );
}

#[test]
fn detects_sync_blocking_io_in_async_context_and_allows_spawn_blocking() {
    // 反例：async fn / async 块内直接调用 std::fs、导入后的 fs::* 与 rusqlite::*
    let bad_async = r#"
        use std::fs;
        use rusqlite::Connection;

        async fn bad_direct() {
            let _ = std::fs::read_to_string("a.txt");
            let _ = fs::remove_file("b.txt");
            let _ = Connection::open("db.sqlite");
        }

        fn bad_async_block() {
            let _fut = async {
                let _ = rusqlite::Connection::open_in_memory();
            };
        }
    "#;
    let bad_report = inspect_rust_source(bad_async, &["net".into()]).expect("valid rust");
    assert!(
        bad_report
            .async_blocking_io
            .contains("std::fs::read_to_string")
    );
    assert!(bad_report.async_blocking_io.contains("fs::remove_file"));
    assert!(bad_report.async_blocking_io.contains("Connection::open"));
    assert!(
        bad_report
            .async_blocking_io
            .contains("rusqlite::Connection::open_in_memory")
    );

    // 正例：同步函数、spawn_blocking 闭包内以及 tokio::fs 调用均允许
    let good_async = r#"
        use std::fs;

        fn sync_ok() {
            let _ = fs::read_to_string("a.txt");
        }

        async fn async_ok() {
            let _ = tokio::fs::read_to_string("a.txt").await;
            let _ = tokio::task::spawn_blocking(|| {
                let _ = fs::read_to_string("b.txt");
                let _ = std::fs::write("c.txt", b"ok");
                let _ = rusqlite::Connection::open_in_memory();
            })
            .await;
        }
    "#;
    let good_report = inspect_rust_source(good_async, &["net".into()]).expect("valid rust");
    assert!(
        good_report.async_blocking_io.is_empty(),
        "unexpected blocking io: {:?}",
        good_report.async_blocking_io
    );
}

#[test]
fn detects_std_fs_references_for_app_allowlist() {
    let with_use = r#"
        use std::fs;
        fn f() {}
    "#;
    assert!(
        inspect_rust_source(with_use, &["app".into()])
            .expect("valid rust")
            .has_std_fs
    );

    let with_path = r#"
        fn f() {
            let _ = std::fs::create_dir_all("x");
        }
    "#;
    assert!(
        inspect_rust_source(with_path, &["app".into()])
            .expect("valid rust")
            .has_std_fs
    );

    let without_std_fs = r#"
        use tokio::fs;
        async fn f() {
            let _ = fs::remove_file("x").await;
        }
    "#;
    assert!(
        !inspect_rust_source(without_std_fs, &["app".into()])
            .expect("valid rust")
            .has_std_fs
    );
}

#[test]
fn counts_detach_method_calls_in_production_code_only() {
    let src = r#"
        fn run(cx: &mut App) {
            cx.spawn(async move |_| {}).detach();
            let task = cx.spawn(async move |_| {});
            task.detach();
            // 注释里的 .detach() 不应计数
            let _s = ".detach()";
        }

        #[cfg(test)]
        fn test_detach(cx: &mut App) {
            cx.spawn(async move |_| {}).detach();
        }
    "#;
    let report = inspect_rust_source(src, &["features".into()]).expect("valid rust");
    assert_eq!(report.detach_call_count, 2);
}

#[test]
fn detects_cx_entity_inside_listener_direct_scope_only() {
    // 反例：在 .listener(...) 闭包直接作用域内调用 cx.entity()
    let bad = r#"
        fn render(cx: &mut Context<Page>) {
            let _btn = button().on_click(cx.listener(|_, _, _, cx| {
                let page = cx.entity();
                trigger_task(page, cx);
            }));
            let _btn2 = button().on_click(cx.listener(move |_, _, _, ctx| {
                if ready {
                    let entity = ctx.entity();
                    trigger_task(entity, ctx);
                }
            }));
        }
    "#;
    let bad_report = inspect_rust_source(bad, &["features".into()]).expect("valid rust");
    assert_eq!(bad_report.listener_entity_calls, 2);

    // 正例：listener 外部调用 cx.entity()、listener 内直接使用 this/cx、以及嵌套 async 块/async 闭包内调用均不误报
    let good = r#"
        fn render(cx: &mut Context<Page>) {
            let entity = cx.entity();
            let _btn = button().on_click(move |_, _, cx| {
                entity.update(cx, |this, cx| this.on_action(cx));
            });
            let _btn2 = button().on_click(cx.listener(|this, _, _, cx| {
                this.trigger(cx);
                let _fut = async move {
                    let _ = cx.entity();
                };
                cx.spawn(async move |weak, cx| {
                    let _ = weak.update(cx, |_, cx| cx.entity());
                })
                .detach();
            }));
        }
    "#;
    let good_report = inspect_rust_source(good, &["features".into()]).expect("valid rust");
    assert_eq!(good_report.listener_entity_calls, 0);
}

#[test]
fn suggests_doc_updates_for_content_and_skin_domains() {
    let hints = xtask::suggest_doc_updates(&[
        "crates/silex-content/src/cache/policy.rs",
        "crates/silex-skin/src/raster/pipeline.rs",
    ]);

    let docs: Vec<&str> = hints.iter().map(|h| h.doc_path).collect();
    assert!(docs.contains(&"docs/reference/specs/content-and-cache.md"));
    assert!(docs.contains(&"docs/reference/specs/skin-and-wardrobe.md"));
}

#[test]
fn extracts_markdown_links_and_skips_code_blocks() {
    let md = r#"
见 [架构](reference/architecture.md) 与 [外部](https://example.com)。
忽略行内代码 `[假链接](missing.md)`。
```markdown
[围栏内链接](also-missing.md)
```
见 [带锚点](specs/ui-design.md#section-1)。
"#;

    let links = xtask::extract_markdown_links(md);
    assert_eq!(
        links,
        vec![
            (2, "reference/architecture.md".to_owned()),
            (2, "https://example.com".to_owned()),
            (7, "specs/ui-design.md#section-1".to_owned()),
        ]
    );
}
