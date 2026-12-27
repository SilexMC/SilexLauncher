use super::*;

#[test]
fn cache_paths_resolve_under_cache_dir() {
    let paths = LauncherPaths::from_root("/tmp/silex-test");
    assert_eq!(
        paths.remote_cache_db(),
        paths.cache_dir.join("remote_cache.db")
    );
    assert_eq!(paths.image_cache_dir(), paths.cache_dir.join("images"));
}

#[test]
fn portable_layout_resolves_beside_exe_and_creates_base_dirs() {
    let sandbox = std::env::temp_dir().join(format!("silex-portable-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&sandbox).unwrap();

    let paths = LauncherPaths::portable_from_exe_dir(&sandbox);
    let expected_root = sandbox.join(PORTABLE_DATA_DIR_NAME);
    assert_eq!(paths.config_dir, expected_root.join("config"));
    assert_eq!(paths.data_dir, expected_root.join("data"));
    assert_eq!(paths.cache_dir, expected_root.join("cache"));
    assert_eq!(paths.logs_dir, expected_root.join("logs"));
    assert_eq!(paths.default_minecraft_dir(), expected_root.join("data"));

    paths.ensure_base_dirs().unwrap();
    assert!(paths.config_dir.is_dir());
    assert!(paths.data_dir.is_dir());
    assert!(paths.cache_dir.is_dir());
    assert!(paths.logs_dir.is_dir());

    let _ = std::fs::remove_dir_all(&sandbox);
}
