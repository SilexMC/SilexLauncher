//! `minecraft/natives` 原生动态库安全解压单元测试（与生产代码物理分离）。

#![expect(
    clippy::expect_used,
    reason = "集成测试夹具辅助函数构造临时 ZIP 时允许直接 expect"
)]

use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use silex_core::error::CoreError;
use silex_core::minecraft::{
    LibraryKind, NativesExtractOptions, ResolvedLibrary, extract_native_reader,
    extract_native_reader_with_limits, natives_dir, prepare_natives, prepare_natives_to_dir,
};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "silex-natives-test-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn build_zip_bytes(entries: &[(&str, Option<&[u8]>)]) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        let options = SimpleFileOptions::default();
        for (name, content) in entries {
            match content {
                Some(bytes) => {
                    writer
                        .start_file(*name, options)
                        .expect("start zip file entry");
                    writer.write_all(bytes).expect("write zip entry bytes");
                }
                None => {
                    writer
                        .add_directory(*name, options)
                        .expect("add zip directory entry");
                }
            }
        }
        writer.finish().expect("finish zip archive");
    }
    cursor.into_inner()
}

#[test]
fn extract_valid_natives_flattens_nested_and_keeps_versioned_so() {
    let temp = unique_temp_dir("valid");
    let target = temp.join("natives");
    let bytes = build_zip_bytes(&[
        ("lwjgl64.dll", Some(b"root-dll")),
        ("windows/x64/org/lwjgl/lwjgl.dll", Some(b"nested-dll")),
        ("linux/x64/libfoo.so.1", Some(b"versioned-so")),
        ("macos/arm64/libglfw.dylib", Some(b"macos-dylib")),
        ("macos/x64/liblegacy.jnilib", Some(b"macos-jnilib")),
    ]);

    let report = extract_native_reader(
        Cursor::new(bytes),
        Path::new("test-natives.jar"),
        &target,
        &[],
    )
    .expect("extract valid natives");

    assert_eq!(report.natives_dir, target);
    assert_eq!(report.skipped_entries, 0);
    assert_eq!(report.extracted_files.len(), 5);
    assert_eq!(
        fs::read(target.join("lwjgl64.dll")).expect("read lwjgl64.dll"),
        b"root-dll"
    );
    assert_eq!(
        fs::read(target.join("lwjgl.dll")).expect("read lwjgl.dll"),
        b"nested-dll"
    );
    assert_eq!(
        fs::read(target.join("libfoo.so.1")).expect("read libfoo.so.1"),
        b"versioned-so"
    );
    assert_eq!(
        fs::read(target.join("libglfw.dylib")).expect("read libglfw.dylib"),
        b"macos-dylib"
    );
    assert_eq!(
        fs::read(target.join("liblegacy.jnilib")).expect("read liblegacy.jnilib"),
        b"macos-jnilib"
    );

    let _ = fs::remove_dir_all(&temp);
}

#[test]
fn extract_filters_meta_inf_exclude_prefixes_and_non_native_files() {
    let temp = unique_temp_dir("filter");
    let target = temp.join("natives");
    let bytes = build_zip_bytes(&[
        ("META-INF/", None),
        ("META-INF/MANIFEST.MF", Some(b"Manifest-Version: 1.0")),
        ("meta-inf/hidden.dll", Some(b"should-skip-case-insensitive")),
        ("ignored/dir/", None),
        ("ignored/dir/skip_me.dll", Some(b"excluded-prefix")),
        ("org/example/Helper.class", Some(b"bytecode")),
        ("README.txt", Some(b"readme")),
        ("lwjgl.dll.sha1", Some(b"checksum")),
        ("libfoo.so.sha1", Some(b"so-checksum")),
        ("windows/x64/openal.dll", Some(b"valid-openal")),
    ]);

    let excludes = vec!["ignored\\dir/".to_owned()];
    let report = extract_native_reader(
        Cursor::new(bytes),
        Path::new("filtered.jar"),
        &target,
        &excludes,
    )
    .expect("extract with filters");

    assert_eq!(report.extracted_files, vec![target.join("openal.dll")]);
    assert_eq!(report.skipped_entries, 9);
    assert!(target.join("openal.dll").exists());
    assert!(!target.join("hidden.dll").exists());
    assert!(!target.join("skip_me.dll").exists());
    assert!(!target.join("Helper.class").exists());
    assert!(!target.join("README.txt").exists());
    assert!(!target.join("lwjgl.dll.sha1").exists());
    assert!(!target.join("libfoo.so.sha1").exists());

    let _ = fs::remove_dir_all(&temp);
}

#[test]
fn extract_rejects_zip_slip_variants_without_leaking_files() {
    let malicious_entries = [
        "../evil.dll",
        "foo/../../evil.dll",
        "/etc/evil.so",
        "C:\\evil.dll",
        "../readme.txt",
    ];

    for malicious in malicious_entries {
        let temp = unique_temp_dir("zipslip");
        let target = temp.join("inner").join("natives");
        let bytes = build_zip_bytes(&[(malicious, Some(b"malicious-payload"))]);

        let err =
            extract_native_reader(Cursor::new(bytes), Path::new("malicious.jar"), &target, &[])
                .expect_err("zip slip must be rejected");

        assert!(
            matches!(err, CoreError::InvalidMetadata { .. }),
            "expected InvalidMetadata for '{malicious}', got {err:?}"
        );
        assert!(!temp.join("evil.dll").exists());
        assert!(!temp.join("inner").join("evil.dll").exists());
        assert!(!target.join("evil.dll").exists());
        assert!(!target.join("evil.so").exists());

        let _ = fs::remove_dir_all(&temp);
    }
}

#[test]
fn prepare_natives_supports_clean_and_reuse_and_rejects_unsafe_version_id() {
    let temp = unique_temp_dir("prepare");
    let mc_root = temp.join(".minecraft");
    let native_zip_path = temp.join("lwjgl-natives.jar");
    let classpath_jar_path = temp.join("lwjgl.jar");

    let native_bytes = build_zip_bytes(&[
        ("META-INF/MANIFEST.MF", Some(b"meta")),
        ("windows/x64/lwjgl.dll", Some(b"lwjgl-bin")),
    ]);
    fs::write(&native_zip_path, native_bytes).expect("write native zip");
    fs::write(&classpath_jar_path, b"not-a-native").expect("write dummy classpath jar");

    let libraries = vec![
        ResolvedLibrary {
            name: "org.lwjgl:lwjgl:3.3.3".to_owned(),
            relative_path: "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3.jar".to_owned(),
            local_path: classpath_jar_path,
            kind: LibraryKind::Classpath,
            on_classpath: true,
            extract_exclude: Vec::new(),
            download_task: None,
        },
        ResolvedLibrary {
            name: "org.lwjgl:lwjgl:3.3.3:natives-windows".to_owned(),
            relative_path: "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar".to_owned(),
            local_path: native_zip_path,
            kind: LibraryKind::Native,
            on_classpath: true,
            extract_exclude: vec!["META-INF/".to_owned()],
            download_task: None,
        },
    ];

    // 1. 复用模式：保留目录内已有旧文件
    let target_dir = natives_dir(&mc_root, "1.21.4");
    fs::create_dir_all(&target_dir).expect("create target dir");
    let stale_file = target_dir.join("stale.dll");
    fs::write(&stale_file, b"old").expect("write stale file");

    let reuse_report = prepare_natives(
        &mc_root,
        "1.21.4",
        &libraries,
        NativesExtractOptions {
            clean_before_extract: false,
        },
    )
    .expect("prepare natives in reuse mode");
    assert_eq!(reuse_report.natives_dir, target_dir);
    assert_eq!(
        reuse_report.extracted_files,
        vec![target_dir.join("lwjgl.dll")]
    );
    assert_eq!(reuse_report.skipped_entries, 1);
    assert!(stale_file.exists(), "reuse mode should keep existing files");
    assert!(target_dir.join("lwjgl.dll").exists());

    // 2. 清理模式：移除旧文件并重新解压
    let clean_report = prepare_natives(
        &mc_root,
        "1.21.4",
        &libraries,
        NativesExtractOptions {
            clean_before_extract: true,
        },
    )
    .expect("prepare natives in clean mode");
    assert_eq!(
        clean_report.extracted_files,
        vec![target_dir.join("lwjgl.dll")]
    );
    assert!(!stale_file.exists(), "clean mode should remove stale files");
    assert!(target_dir.join("lwjgl.dll").exists());

    // 3. 拦截非法 version_id（含 Windows 保留设备名与尾部点号）
    for bad_id in [
        "",
        ".",
        "..",
        "../escape",
        "a/b",
        "a\\b",
        "C:1.21",
        "CON",
        "NUL.txt",
        "1.21.4.",
    ] {
        let err = prepare_natives(
            &mc_root,
            bad_id,
            &libraries,
            NativesExtractOptions::default(),
        )
        .expect_err("unsafe version_id must be rejected");
        assert!(
            matches!(err, CoreError::InvalidMetadata { .. }),
            "expected InvalidMetadata for version_id '{bad_id}', got {err:?}"
        );
    }

    // 4. Plan A: prepare_natives_to_dir 直接解压至实例 natives 目录并跳过非原生库
    let instance_natives = temp.join("instance").join("natives");
    let dir_report = prepare_natives_to_dir(
        &instance_natives,
        &libraries,
        NativesExtractOptions {
            clean_before_extract: true,
        },
    )
    .expect("prepare_natives_to_dir should succeed");
    assert_eq!(dir_report.natives_dir, instance_natives);
    assert_eq!(
        dir_report.extracted_files,
        vec![instance_natives.join("lwjgl.dll")]
    );
    assert!(instance_natives.join("lwjgl.dll").exists());

    let _ = fs::remove_dir_all(&temp);
}

#[test]
fn extract_rejects_single_entry_and_cumulative_zip_bombs() {
    let temp = unique_temp_dir("zipbomb");
    let target = temp.join("natives");

    // 单文件超限（声明大小超出 max_entry_bytes）
    let single_payload = vec![b'A'; 1024];
    let single_zip = build_zip_bytes(&[("windows/x64/huge.dll", Some(&single_payload))]);
    let single_err = extract_native_reader_with_limits(
        Cursor::new(single_zip),
        Path::new("bomb-single.jar"),
        &target,
        &[],
        512,
        4096,
    )
    .expect_err("single entry exceeding limit must fail");
    assert!(matches!(single_err, CoreError::InvalidMetadata { .. }));
    assert!(!target.join("huge.dll").exists());

    // 累计大小超限（单文件均合规，但两文件合计超出 max_total_bytes）
    let part = vec![b'B'; 600];
    let multi_zip = build_zip_bytes(&[
        ("windows/x64/part1.dll", Some(&part)),
        ("windows/x64/part2.dll", Some(&part)),
    ]);
    let total_err = extract_native_reader_with_limits(
        Cursor::new(multi_zip),
        Path::new("bomb-total.jar"),
        &target,
        &[],
        1024,
        1000,
    )
    .expect_err("cumulative size exceeding limit must fail");
    assert!(matches!(total_err, CoreError::InvalidMetadata { .. }));
    assert!(
        !target.join("part2.dll").exists(),
        "overflowing partial file must be removed"
    );

    let _ = fs::remove_dir_all(&temp);
}
