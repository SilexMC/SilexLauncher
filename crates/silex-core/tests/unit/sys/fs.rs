use std::path::{Path, PathBuf};

#[cfg(unix)]
use super::create_validated_symlink;
use super::{join_safe_relative_path, validate_relative_path, validate_symlink_target};

#[test]
fn validates_safe_relative_paths() {
    assert_eq!(
        validate_relative_path("bin/java").unwrap(),
        PathBuf::from("bin").join("java")
    );
    assert_eq!(
        validate_relative_path(r"mods\fabric\api.jar").unwrap(),
        PathBuf::from("mods").join("fabric").join("api.jar")
    );
    assert_eq!(
        validate_relative_path("single.txt").unwrap(),
        PathBuf::from("single.txt")
    );
}

#[test]
fn rejects_unsafe_relative_paths() {
    for raw in [
        "",
        "/",
        "\\",
        ".",
        "..",
        "./bin/java",
        "bin/./java",
        "bin/../java",
        "../outside",
        "/etc/passwd",
        r"\Windows\System32",
        r"\\server\share\file",
        "C:/Windows/System32",
        r"c:\Windows\System32",
        "C:relative",
        "foo//bar",
        "foo/bar/",
        "foo/\0bar",
        "foo/\nbar",
    ] {
        assert!(
            validate_relative_path(raw).is_err(),
            "expected unsafe relative path to fail: {raw:?}"
        );
    }
}

#[test]
fn join_safe_relative_path_combines_base_and_relative() {
    let base = Path::new("sandbox_root");
    assert_eq!(
        join_safe_relative_path(base, "com/mojang/authlib.jar").unwrap(),
        base.join("com").join("mojang").join("authlib.jar")
    );
    assert!(join_safe_relative_path(base, "../escape.jar").is_err());
    assert!(join_safe_relative_path(base, "/abs/path.jar").is_err());
}

#[test]
fn validates_safe_relative_symlink_targets() {
    assert_eq!(
        validate_symlink_target(Path::new("bin/java"), "javaw").unwrap(),
        PathBuf::from("bin/javaw")
    );
    assert_eq!(
        validate_symlink_target(
            Path::new("jre/lib/amd64/libjsig.so"),
            "../../lib/libjsig.so"
        )
        .unwrap(),
        PathBuf::from("jre/lib/libjsig.so")
    );
    assert_eq!(
        validate_symlink_target(Path::new("bin/java"), "../lib/server/libjvm.so").unwrap(),
        PathBuf::from("lib/server/libjvm.so")
    );
}

#[test]
fn rejects_escaping_or_absolute_symlink_targets() {
    assert!(validate_symlink_target(Path::new("bin/evil"), "/etc/passwd").is_err());
    assert!(validate_symlink_target(Path::new("bin/evil"), "C:/Windows/System32").is_err());
    assert!(validate_symlink_target(Path::new("bin/evil"), r"c:\Windows\System32").is_err());
    assert!(validate_symlink_target(Path::new("bin/evil"), r"\\server\share\file").is_err());
    assert!(validate_symlink_target(Path::new("bin/evil"), "../../outside").is_err());
    assert!(validate_symlink_target(Path::new("top_link"), "../outside").is_err());
    assert!(validate_symlink_target(Path::new("bin/self"), "..").is_err());
    assert!(validate_symlink_target(Path::new("top"), ".").is_err());
    assert!(validate_symlink_target(Path::new("bin/empty"), "").is_err());
}

#[cfg(unix)]
#[test]
fn create_validated_symlink_rejects_symlink_ancestor() {
    let root = std::env::temp_dir().join(format!("silex-fs-symlink-{}", uuid::Uuid::new_v4()));
    let real_dir = root.join("real");
    std::fs::create_dir_all(&real_dir).unwrap();
    std::os::unix::fs::symlink(&real_dir, root.join("link_dir")).unwrap();

    let err = create_validated_symlink(&root, Path::new("link_dir/child"), "target").unwrap_err();
    assert!(err.to_string().contains("symlink ancestor"));

    let _ = std::fs::remove_dir_all(&root);
}
