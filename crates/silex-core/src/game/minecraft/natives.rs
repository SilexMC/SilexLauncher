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
use crate::game::minecraft::libraries::{LibraryKind, ResolvedLibrary};

/// 单个原生动态库归档条目的默认最大解压字节数（128 MiB）。
pub const MAX_NATIVE_ENTRY_BYTES: u64 = 128 * 1024 * 1024;
/// 单次或批量原生动态库解压的默认最大累计解压字节数（512 MiB）。
pub const MAX_NATIVE_TOTAL_BYTES: u64 = 512 * 1024 * 1024;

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

/// 从任意可定位读取器按默认上限（单文件 128 MiB / 总计 512 MiB）安全解压单个原生库归档。
pub fn extract_native_reader<R: Read + Seek>(
    reader: R,
    source_label: &Path,
    target_dir: &Path,
    exclude_prefixes: &[String],
) -> Result<NativesExtractReport> {
    extract_native_reader_with_limits(
        reader,
        source_label,
        target_dir,
        exclude_prefixes,
        MAX_NATIVE_ENTRY_BYTES,
        MAX_NATIVE_TOTAL_BYTES,
    )
}

/// 从任意可定位读取器按显式单文件与累计字节上限安全解压单个原生库 ZIP 归档至 `target_dir`。
///
/// 对归档内每一个条目均先执行 Zip Slip 路径校验（包含目录与非动态库条目），
/// 并在声明大小与流式读取双重维度拦截 Zip Bomb；超限时删除半成品文件并返回 [`CoreError::InvalidMetadata`]。
pub fn extract_native_reader_with_limits<R: Read + Seek>(
    reader: R,
    source_label: &Path,
    target_dir: &Path,
    exclude_prefixes: &[String],
    max_entry_bytes: u64,
    max_total_bytes: u64,
) -> Result<NativesExtractReport> {
    let mut remaining_total = max_total_bytes;
    extract_native_reader_inner(
        reader,
        source_label,
        target_dir,
        exclude_prefixes,
        max_entry_bytes,
        &mut remaining_total,
    )
}

/// 内部解压实现：共享 `remaining_total_bytes` 以跨多个归档累计校验总解压体积。
fn extract_native_reader_inner<R: Read + Seek>(
    reader: R,
    source_label: &Path,
    target_dir: &Path,
    exclude_prefixes: &[String],
    max_entry_bytes: u64,
    remaining_total_bytes: &mut u64,
) -> Result<NativesExtractReport> {
    fs::create_dir_all(target_dir).map_err(|source| CoreError::Io {
        path: target_dir.to_path_buf(),
        source,
    })?;

    let mut archive = ZipArchive::new(reader).map_err(|err| map_zip_error(source_label, err))?;
    let mut extracted_files = Vec::new();
    let mut skipped_entries = 0usize;

    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|err| map_zip_error(source_label, err))?;
        let raw_name = entry
            .name()
            .map_err(|err| map_zip_error(source_label, err))?
            .into_owned();

        // 先对原始条目名做严格 Zip Slip 拦截，无论该条目是否为目录或非动态库。
        let enclosed_path =
            validate_zip_entry_path(&raw_name, entry.enclosed_name(), source_label)?;
        let normalized = raw_name.replace('\\', "/");

        if entry.is_dir()
            || normalized.ends_with('/')
            || is_excluded_entry(&normalized, exclude_prefixes)
        {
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

        let declared_size = entry.size();
        if declared_size > max_entry_bytes || declared_size > *remaining_total_bytes {
            return Err(CoreError::InvalidMetadata {
                detail: format!(
                    "native archive entry '{raw_name}' in '{}' exceeds extraction size limit ({declared_size} bytes)",
                    source_label.display()
                ),
            });
        }

        let effective_limit = max_entry_bytes.min(*remaining_total_bytes);
        let output_path = target_dir.join(file_name);
        let mut output_file = File::create(&output_path).map_err(|source| CoreError::Io {
            path: output_path.clone(),
            source,
        })?;
        let mut limited = entry.take(effective_limit.saturating_add(1));
        let copy_result = io::copy(&mut limited, &mut output_file);
        drop(limited);
        drop(output_file);

        let written = match copy_result {
            Ok(bytes) => bytes,
            Err(source) => {
                let _ = fs::remove_file(&output_path);
                return Err(CoreError::Io {
                    path: output_path,
                    source,
                });
            }
        };

        if written > max_entry_bytes || written > *remaining_total_bytes {
            let _ = fs::remove_file(&output_path);
            return Err(CoreError::InvalidMetadata {
                detail: format!(
                    "native archive entry '{raw_name}' in '{}' exceeded extraction size limit during streaming",
                    source_label.display()
                ),
            });
        }

        *remaining_total_bytes = remaining_total_bytes.saturating_sub(written);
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

/// 将全部平台原生库（`LibraryKind::Native`）安全解压至指定目标目录，跨归档累计校验总字节上限。
pub fn prepare_natives_to_dir(
    target_dir: &Path,
    libraries: &[ResolvedLibrary],
    options: NativesExtractOptions,
) -> Result<NativesExtractReport> {
    if options.clean_before_extract && target_dir.exists() {
        fs::remove_dir_all(target_dir).map_err(|source| CoreError::Io {
            path: target_dir.to_path_buf(),
            source,
        })?;
    }
    fs::create_dir_all(target_dir).map_err(|source| CoreError::Io {
        path: target_dir.to_path_buf(),
        source,
    })?;

    let mut extracted_files = Vec::new();
    let mut skipped_entries = 0usize;
    let mut remaining_total = MAX_NATIVE_TOTAL_BYTES;

    for lib in libraries
        .iter()
        .filter(|lib| lib.kind == LibraryKind::Native)
    {
        let file = File::open(&lib.local_path).map_err(|source| CoreError::Io {
            path: lib.local_path.clone(),
            source,
        })?;
        let report = extract_native_reader_inner(
            file,
            &lib.local_path,
            target_dir,
            &lib.extract_exclude,
            MAX_NATIVE_ENTRY_BYTES,
            &mut remaining_total,
        )?;
        extracted_files.extend(report.extracted_files);
        skipped_entries += report.skipped_entries;
    }

    Ok(NativesExtractReport {
        natives_dir: target_dir.to_path_buf(),
        extracted_files,
        skipped_entries,
    })
}

/// 为指定 Minecraft 版本准备 `natives/` 目录并批量解压全部平台原生库。
pub fn prepare_natives(
    mc_root: &Path,
    version_id: &str,
    libraries: &[ResolvedLibrary],
    options: NativesExtractOptions,
) -> Result<NativesExtractReport> {
    validate_version_id(version_id)?;
    prepare_natives_to_dir(&natives_dir(mc_root, version_id), libraries, options)
}

/// 校验版本标识为跨平台安全单段路径标识符（映射为 [`CoreError::InvalidMetadata`]）。
fn validate_version_id(version_id: &str) -> Result<()> {
    crate::platform::config::validate_safe_id("version id", version_id).map_err(|err| match err {
        CoreError::InvalidConfig { detail } => CoreError::InvalidMetadata { detail },
        other => other,
    })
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
