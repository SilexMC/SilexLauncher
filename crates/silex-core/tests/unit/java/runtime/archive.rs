use std::fs::{self, File};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::GzEncoder;
use tar::{Builder, EntryType, Header};
use uuid::Uuid;

use super::{extract_archive, promote_staging_dir, validate_symlink_target};

fn make_temp_dir(prefix: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("silex-{prefix}-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn build_tar_gz(path: &Path, entries: &[(&str, EntryType, &[u8], Option<&str>)]) {
    let file = File::create(path).unwrap();
    let encoder = GzEncoder::new(file, Compression::default());
    let mut builder = Builder::new(encoder);

    for &(name, entry_type, content, link_target) in entries {
        let mut header = Header::new_gnu();
        header.set_entry_type(entry_type);
        header.set_size(if entry_type == EntryType::Regular {
            content.len() as u64
        } else {
            0
        });
        header.set_mode(0o644);
        header.set_cksum();

        match link_target {
            Some(target) => builder.append_link(&mut header, name, target).unwrap(),
            None => builder.append_data(&mut header, name, content).unwrap(),
        }
    }

    let encoder = builder.into_inner().unwrap();
    encoder.finish().unwrap();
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

#[test]
fn extract_tar_gz_rejects_escaping_symlink() {
    let root = make_temp_dir("java-tar-escape");
    let archive = root.join("malicious.tar.gz");
    let dest = root.join("dest");

    build_tar_gz(
        &archive,
        &[
            (
                "jdk-21/bin/evil",
                EntryType::Symlink,
                &[],
                Some("../../outside"),
            ),
            (
                "jdk-21/bin/evil/pwned.txt",
                EntryType::Regular,
                b"pwned",
                None,
            ),
        ],
    );

    let err = extract_archive(&archive, &dest, true).unwrap_err();
    assert!(err.to_string().contains("escapes runtime root"));
    assert!(!root.join("outside").exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn extract_tar_gz_rejects_absolute_symlink() {
    let root = make_temp_dir("java-tar-abs");
    let archive = root.join("abs.tar.gz");
    let dest = root.join("dest");

    build_tar_gz(
        &archive,
        &[
            ("jdk-21/bin/java", EntryType::Regular, b"ok", None),
            (
                "jdk-21/bin/abs",
                EntryType::Symlink,
                &[],
                Some("/etc/passwd"),
            ),
        ],
    );

    let err = extract_archive(&archive, &dest, true).unwrap_err();
    assert!(err.to_string().contains("absolute symlink target"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn extract_tar_gz_accepts_valid_relative_symlink() {
    let root = make_temp_dir("java-tar-ok");
    let archive = root.join("valid.tar.gz");
    let dest = root.join("dest");

    build_tar_gz(
        &archive,
        &[
            ("jdk-21/lib/libjvm.so", EntryType::Regular, b"jvm", None),
            (
                "jdk-21/bin/java-link",
                EntryType::Symlink,
                &[],
                Some("../lib/libjvm.so"),
            ),
        ],
    );

    extract_archive(&archive, &dest, true).unwrap();
    assert_eq!(fs::read(dest.join("lib/libjvm.so")).unwrap(), b"jvm");

    #[cfg(unix)]
    {
        let target = fs::read_link(dest.join("bin/java-link")).unwrap();
        assert_eq!(target, PathBuf::from("../lib/libjvm.so"));
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn promote_staging_dir_replaces_existing_and_cleans_backup() {
    let root = make_temp_dir("java-promote-replace");
    let final_dir = root.join("java-21-mojang");
    let staging_dir = root.join("java-21-mojang.staging");

    fs::create_dir_all(&final_dir).unwrap();
    fs::write(final_dir.join("marker.txt"), b"old").unwrap();

    fs::create_dir_all(&staging_dir).unwrap();
    fs::write(staging_dir.join("marker.txt"), b"new").unwrap();

    promote_staging_dir(&staging_dir, &final_dir).unwrap();

    assert_eq!(fs::read(final_dir.join("marker.txt")).unwrap(), b"new");
    assert!(!staging_dir.exists());

    // 确认同级目录无残留 `.old` 备份目录。
    let leftover_backups: Vec<_> = fs::read_dir(&root)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".old"))
        .collect();
    assert!(leftover_backups.is_empty());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn promote_staging_dir_rolls_back_when_staging_rename_fails() {
    let root = make_temp_dir("java-promote-rollback");
    let final_dir = root.join("java-21-mojang");
    let missing_staging = root.join("java-21-mojang.missing-staging");

    fs::create_dir_all(&final_dir).unwrap();
    fs::write(final_dir.join("marker.txt"), b"old-intact").unwrap();

    let res = promote_staging_dir(&missing_staging, &final_dir);
    assert!(res.is_err());

    // 失败后旧目录必须完整回滚，且不残留 `.old` 备份。
    assert_eq!(
        fs::read(final_dir.join("marker.txt")).unwrap(),
        b"old-intact"
    );
    let leftover_backups: Vec<_> = fs::read_dir(&root)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".old"))
        .collect();
    assert!(leftover_backups.is_empty());

    let _ = fs::remove_dir_all(&root);
}
