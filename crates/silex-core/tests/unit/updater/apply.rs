use std::path::Path;

use super::{append_extension, hex_lower, validate_executable_header};

#[test]
fn appends_suffix_preserving_existing_extension() {
    let p = Path::new("C:/Apps/silex-app.exe");
    assert_eq!(
        append_extension(p, "old"),
        Path::new("C:/Apps/silex-app.exe.old")
    );
}

#[test]
fn validates_executable_magic_bytes() {
    let dir = std::env::temp_dir().join(format!("silex-updater-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();

    let bad = dir.join("bad.exe");
    std::fs::write(&bad, b"<html>404</html>").unwrap();
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    assert!(validate_executable_header(&bad).is_err());

    let good = dir.join("good.bin");
    #[cfg(target_os = "linux")]
    std::fs::write(&good, b"\x7fELFdummy").unwrap();
    #[cfg(not(target_os = "linux"))]
    std::fs::write(&good, b"MZ\x90\x00dummy").unwrap();
    assert!(validate_executable_header(&good).is_ok());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn formats_hex_lowercase() {
    assert_eq!(hex_lower(&[0x00, 0xab, 0xff]), "00abff");
}
