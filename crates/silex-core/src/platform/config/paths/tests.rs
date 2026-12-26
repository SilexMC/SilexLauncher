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
