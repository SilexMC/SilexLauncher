//! Minecraft 原生动态库（Natives）安全解压器。
//!
//! 负责将平台筛选出的 native `.jar`/`.zip` 解压至 `<mc_root>/versions/<id>/natives/`，
//! 在解压前对所有归档条目执行严格的 Zip Slip 路径安全校验，并过滤元数据与非动态库文件。

use std::fs::{self, File};
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};

use zip::ZipArchive;
use zip::result::ZipError;

use crate::error::{CoreError, Result};
use crate::minecraft::libraries::{LibraryKind, ResolvedLibrary};

/// 返回指定版本的原生动态库解压目录（`<mc_root>/versions/<version_id>/natives`）。
pub fn natives_dir(mc_root: &Path, version_id: &str) -> PathBuf {
    mc_root.join("versions").join(version_id).join("natives")
}

/// 原生动态库解压选项。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NativesExtractOptions {
    /// 是否在解压前清空并重建目标 `natives/` 目录；默认 `false`（复用已有目录）。
    pub clean_before_extract: bool,
}

/// 单次或批量原生动态库解压结果摘要。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativesExtractReport {
    /// 目标 `natives/` 目录路径。
    pub natives_dir: PathBuf,
    /// 本次成功解压落盘的动态库文件完整路径列表。
    pub extracted_files: Vec<PathBuf>,
    /// 被过滤跳过的归档条目数量（目录、`META-INF/`、排除前缀、非动态库文件）。
    pub skipped_entries: usize,
}

/// 从任意可定位读取器安全解压单个原生库 ZIP 归档至 `target_dir`。
///
/// 对归档内每一个条目均先执行 Zip Slip 路径校验（包含目录与非动态库条目），
/// 发现路径穿越、绝对路径或盘符前缀时立即返回 [`CoreError::InvalidMetadata`]。
pub fn extract_native_reader<R: Read + Seek>(
    reader: R,
    source_label: &Path,
    target_dir: &Path,
    exclude_prefixes: &[String],
) -> Result<NativesExtractReport> {
    fs::create_dir_all(target_dir).map_err(|source| CoreError::Io {
        path: target_dir.to_path_buf(),
        source,
    })?;

    let mut archive = ZipArchive::new(reader).map_err(|err| map_zip_error(source_label, err))?;
    let mut extracted_files = Vec::new();
    let mut skipped_entries = 0usize;

    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|err| map_zip_error(source_label, err))?;
        let raw_name = entry.name().to_owned();

        // 先对原始条目名做严格 Zip Slip 拦截，无论该条目是否为目录或非动态库。
        let enclosed_path =
            validate_zip_entry_path(&raw_name, entry.enclosed_name(), source_label)?;
        let normalized = raw_name.replace('\\', "/");

        if entry.is_dir() || normalized.ends_with('/') {
            skipped_entries += 1;
            continue;
        }

        if is_excluded_entry(&normalized, exclude_prefixes) {
            skipped_entries += 1;
            continue;
        }

        let Some(file_name) = enclosed_path.file_name().and_then(|name| name.to_str()) else {
            return Err(CoreError::InvalidMetadata {
                detail: format!(
                    "unsafe native archive entry '{raw_name}' in '{}'",
                    source_label.display()
                ),
            });
        };

        if !is_native_library_file(file_name) {
            skipped_entries += 1;
            continue;
        }

        let output_path = target_dir.join(file_name);
        let mut output_file = File::create(&output_path).map_err(|source| CoreError::Io {
            path: output_path.clone(),
            source,
        })?;
        io::copy(&mut entry, &mut output_file).map_err(|source| CoreError::Io {
            path: output_path.clone(),
            source,
        })?;
        extracted_files.push(output_path);
    }

    Ok(NativesExtractReport {
        natives_dir: target_dir.to_path_buf(),
        extracted_files,
        skipped_entries,
    })
}

/// 从本地文件安全解压单个原生库 ZIP 归档至 `target_dir`。
pub fn extract_native_zip(
    archive_path: &Path,
    target_dir: &Path,
    exclude_prefixes: &[String],
) -> Result<NativesExtractReport> {
    let file = File::open(archive_path).map_err(|source| CoreError::Io {
        path: archive_path.to_path_buf(),
        source,
    })?;
    extract_native_reader(file, archive_path, target_dir, exclude_prefixes)
}

/// 为指定 Minecraft 版本准备 `natives/` 目录并批量解压全部平台原生库。
pub fn prepare_natives(
    mc_root: &Path,
    version_id: &str,
    libraries: &[ResolvedLibrary],
    options: NativesExtractOptions,
) -> Result<NativesExtractReport> {
    validate_version_id(version_id)?;

    let target_dir = natives_dir(mc_root, version_id);
    if options.clean_before_extract && target_dir.exists() {
        fs::remove_dir_all(&target_dir).map_err(|source| CoreError::Io {
            path: target_dir.clone(),
            source,
        })?;
    }
    fs::create_dir_all(&target_dir).map_err(|source| CoreError::Io {
        path: target_dir.clone(),
        source,
    })?;

    let mut extracted_files = Vec::new();
    let mut skipped_entries = 0usize;

    for lib in libraries
        .iter()
        .filter(|lib| lib.kind == LibraryKind::Native)
    {
        let report = extract_native_zip(&lib.local_path, &target_dir, &lib.extract_exclude)?;
        extracted_files.extend(report.extracted_files);
        skipped_entries += report.skipped_entries;
    }

    Ok(NativesExtractReport {
        natives_dir: target_dir,
        extracted_files,
        skipped_entries,
    })
}

/// 校验版本标识为单一安全目录段，防止路径穿越。
fn validate_version_id(version_id: &str) -> Result<()> {
    if version_id.is_empty()
        || version_id == "."
        || version_id == ".."
        || version_id.contains('/')
        || version_id.contains('\\')
        || version_id.contains(':')
        || version_id.contains('\0')
    {
        return Err(CoreError::InvalidMetadata {
            detail: format!("unsafe version id '{version_id}'"),
        });
    }
    Ok(())
}

/// 校验归档条目路径是否存在 Zip Slip 风险并返回安全相对路径。
fn validate_zip_entry_path(
    raw_name: &str,
    enclosed_name: Option<PathBuf>,
    source_label: &Path,
) -> Result<PathBuf> {
    let has_drive_prefix = raw_name.len() >= 2
        && raw_name.as_bytes()[0].is_ascii_alphabetic()
        && raw_name.as_bytes()[1] == b':';
    let has_parent_segment = raw_name.split(['/', '\\']).any(|segment| segment == "..");

    if raw_name.is_empty()
        || raw_name.contains('\0')
        || raw_name.starts_with('/')
        || raw_name.starts_with('\\')
        || has_drive_prefix
        || has_parent_segment
    {
        return Err(CoreError::InvalidMetadata {
            detail: format!(
                "zip slip detected in archive '{}': unsafe entry '{raw_name}'",
                source_label.display()
            ),
        });
    }

    enclosed_name.ok_or_else(|| CoreError::InvalidMetadata {
        detail: format!(
            "zip slip detected in archive '{}': unenclosed entry '{raw_name}'",
            source_label.display()
        ),
    })
}

/// 判断规整后的条目路径是否应因 `META-INF/` 或自定义 `exclude_prefixes` 被跳过。
fn is_excluded_entry(normalized_path: &str, exclude_prefixes: &[String]) -> bool {
    let lower = normalized_path.to_ascii_lowercase();
    if lower.starts_with("meta-inf/") || lower == "meta-inf" {
        return true;
    }
    exclude_prefixes.iter().any(|prefix| {
        let normalized_prefix = prefix.replace('\\', "/");
        !normalized_prefix.is_empty() && normalized_path.starts_with(&normalized_prefix)
    })
}

/// 判断文件名是否为支持的跨平台原生动态库（含 Linux 版本化 `.so.<ver>`）。
fn is_native_library_file(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    if lower.ends_with(".dll")
        || lower.ends_with(".so")
        || lower.ends_with(".dylib")
        || lower.ends_with(".jnilib")
    {
        return true;
    }
    if let Some((_, version_suffix)) = lower.split_once(".so.") {
        return !version_suffix.is_empty()
            && version_suffix
                .split('.')
                .all(|part| !part.is_empty() && part.chars().all(|ch| ch.is_ascii_digit()));
    }
    false
}

/// 将 `zip` 错误统一映射为 [`CoreError`]。
fn map_zip_error(source_label: &Path, err: ZipError) -> CoreError {
    match err {
        ZipError::Io(source) => CoreError::Io {
            path: source_label.to_path_buf(),
            source,
        },
        other => CoreError::InvalidMetadata {
            detail: format!(
                "invalid native zip archive '{}': {other}",
                source_label.display()
            ),
        },
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::io::{Cursor, Write};
    use std::time::{SystemTime, UNIX_EPOCH};

    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;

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
                extract_exclude: Vec::new(),
                download_task: None,
            },
            ResolvedLibrary {
                name: "org.lwjgl:lwjgl:3.3.3:natives-windows".to_owned(),
                relative_path: "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar".to_owned(),
                local_path: native_zip_path,
                kind: LibraryKind::Native,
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

        // 3. 拦截非法 version_id
        for bad_id in ["", ".", "..", "../escape", "a/b", "a\\b", "C:1.21"] {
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

        let _ = fs::remove_dir_all(&temp);
    }
}
