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
