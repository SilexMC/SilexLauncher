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

#[test]
fn detects_macos_app_bundle_parent_correctly() {
    let inside = Path::new("/Applications/SilexLauncher.app/Contents/MacOS/SilexLauncher");
    assert_eq!(
        macos_app_bundle_parent(inside),
        Some(PathBuf::from("/Applications"))
    );

    let custom = Path::new("/Users/tester/Desktop/SilexLauncher.app/Contents/MacOS/silex-app");
    assert_eq!(
        macos_app_bundle_parent(custom),
        Some(PathBuf::from("/Users/tester/Desktop"))
    );

    let plain_bin = Path::new("/usr/local/bin/silex-app");
    assert_eq!(macos_app_bundle_parent(plain_bin), None);
}

#[test]
fn resolves_runtime_exe_path_respecting_platform() {
    let current = Some(PathBuf::from("/tmp/.mount_Silex/usr/bin/silex-app"));
    let appimage = Some(PathBuf::from("/home/user/Desktop/SilexLauncher.AppImage"));
    let resolved = resolve_runtime_exe_path(current.clone(), appimage.clone());
    if cfg!(target_os = "linux") {
        assert_eq!(resolved, appimage);
    } else {
        assert_eq!(resolved, current);
    }
}
