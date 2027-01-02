//! 单人世界存档导入（支持文件夹与 `.zip` 压缩包）。
//!
//! 提供单路径与批量导入能力，内置：
//! - 文件夹直接导入与单层套壳目录自动解包；
//! - ZIP 归档预扫描（防 Zip Slip、条目数上限、声明与实际解压总大小双重上限）；
//! - 目标目录名跨平台非法字符清洗、Windows 保留名规避与 ` (2)` 自动去重；
//! - RAII 失败清理守卫，确保任意环节出错时不残留半成品目录。

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};

use zip::ZipArchive;
use zip::read::ZipFile;

use crate::error::{CoreError, Result};
use crate::instance::world::model::{LEVEL_DAT_FILE_NAME, WorldSummary};
use crate::instance::world::parser::load_world;
use crate::sys::fs::validate_relative_path;
use crate::sys::id::validate_safe_id;

/// ZIP 归档允许的最大条目数上限。
const MAX_ARCHIVE_ENTRIES: usize = 200_000;

/// ZIP 归档允许的最大解压总字节数上限（4 GiB）。
const MAX_ARCHIVE_UNCOMPRESSED_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// 文件夹递归复制最大允许目录深度。
const MAX_COPY_DEPTH: usize = 64;

/// 目录名清洗结果为空或命中保留名时的默认回退名称。
const DEFAULT_WORLD_DIR_NAME: &str = "world";

/// 清洗后的世界目录名最大字符数。
const MAX_WORLD_DIR_NAME_CHARS: usize = 120;

/// 同名冲突时追加序号的最大上限（` (2)` .. ` (9999)`）。
const MAX_DUPLICATE_SUFFIX: u32 = 9999;

/// 世界存档导入失败的强类型分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorldImportFailureKind {
    /// 源路径不存在。
    NotFound,
    /// 不支持的源路径类型或文件扩展名（仅支持目录与 `.zip`）。
    UnsupportedFormat,
    /// 源目录或归档中未找到唯一的合法 `level.dat`。
    MissingLevelDat,
    /// ZIP 压缩包损坏或无法解析。
    InvalidArchive,
    /// ZIP 压缩包包含越界或非法路径（Zip Slip 防护触发）。
    UnsafeArchivePath,
    /// ZIP 压缩包条目数或解压总大小超过安全上限。
    ArchiveTooLarge,
    /// 目标 `saves` 目录无效、与源目录存在递归包含或无法分配唯一目录名。
    InvalidDestination,
    /// 文件系统读写 I/O 错误。
    Io,
}

/// 批量导入过程中单个源路径的失败记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldImportFailure {
    /// 导入失败的原始路径。
    pub source: PathBuf,
    /// 失败分类。
    pub kind: WorldImportFailureKind,
}

/// 批量导入世界存档的汇总报告。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorldImportReport {
    /// 成功导入并完成元数据解析的世界摘要列表。
    pub imported: Vec<WorldSummary>,
    /// 导入失败的源路径与原因分类列表。
    pub failed: Vec<WorldImportFailure>,
}

/// 内部带分类信息的导入错误，避免通过字符串匹配推导 [`WorldImportFailureKind`]。
struct ImportError {
    kind: WorldImportFailureKind,
    core: CoreError,
}

impl ImportError {
    fn io(path: &Path, source: io::Error) -> Self {
        let kind = if source.kind() == ErrorKind::NotFound {
            WorldImportFailureKind::NotFound
        } else {
            WorldImportFailureKind::Io
        };
        Self {
            kind,
            core: CoreError::io(path, source),
        }
    }

    fn invalid_config(kind: WorldImportFailureKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            core: CoreError::InvalidConfig {
                detail: detail.into(),
            },
        }
    }

    fn invalid_metadata(kind: WorldImportFailureKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            core: CoreError::InvalidMetadata {
                detail: detail.into(),
            },
        }
    }
}

/// RAII 目录清理守卫：未显式调用 [`Self::commit`] 时在析构阶段自动删除半成品目标目录。
struct CleanupDirGuard {
    path: Option<PathBuf>,
}

impl CleanupDirGuard {
    fn new(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    fn commit(&mut self) {
        self.path = None;
    }
}

impl Drop for CleanupDirGuard {
    fn drop(&mut self) {
        if let Some(dir) = self.path.take() {
            drop(fs::remove_dir_all(&dir));
        }
    }
}

/// ZIP 归档预扫描后确定的导入计划。
struct ZipImportPlan {
    /// 需要剥离的世界根目录前缀；`None` 表示 `level.dat` 位于归档根部。
    strip_prefix: Option<PathBuf>,
    /// 未清洗的默认世界目录名。
    raw_world_name: String,
    /// 各索引对应的已校验相对路径（跳过根目录占位与符号链接时为 `None`）。
    normalized_paths: Vec<Option<PathBuf>>,
}

/// 从单个文件夹或 `.zip` 压缩包导入世界存档至目标 `saves_dir`。
///
/// - 文件夹支持直接包含 `level.dat` 或单层唯一子目录套壳自动解包；
/// - `.zip` 压缩包支持根部 `level.dat` 或唯一前缀子目录套壳自动解包；
/// - 同名冲突自动按 `<name> (2)`、`<name> (3)`... 分配唯一目录名；
/// - 任意阶段失败都会自动清理半成品目录，成功时返回 [`load_world`] 解析出的 [`WorldSummary`]。
pub fn import_world_path(saves_dir: &Path, source_path: &Path) -> Result<WorldSummary> {
    import_world_path_inner(saves_dir, source_path).map_err(|err| err.core)
}

/// 批量导入多个世界存档路径，逐项容错并汇总成功与失败结果。
pub fn import_world_paths(saves_dir: &Path, source_paths: &[PathBuf]) -> WorldImportReport {
    let mut report = WorldImportReport::default();
    for source_path in source_paths {
        match import_world_path_inner(saves_dir, source_path) {
            Ok(summary) => report.imported.push(summary),
            Err(err) => report.failed.push(WorldImportFailure {
                source: source_path.clone(),
                kind: err.kind,
            }),
        }
    }
    report
}

fn import_world_path_inner(
    saves_dir: &Path,
    source_path: &Path,
) -> std::result::Result<WorldSummary, ImportError> {
    let meta = fs::metadata(source_path).map_err(|err| ImportError::io(source_path, err))?;
    ensure_saves_dir(saves_dir)?;

    if meta.is_dir() {
        import_world_directory(saves_dir, source_path)
    } else if meta.is_file() {
        let is_zip = source_path
            .extension()
            .and_then(OsStr::to_str)
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
        if is_zip {
            import_world_zip(saves_dir, source_path)
        } else {
            Err(ImportError::invalid_config(
                WorldImportFailureKind::UnsupportedFormat,
                format!(
                    "unsupported world archive format: {}",
                    source_path.display()
                ),
            ))
        }
    } else {
        Err(ImportError::invalid_config(
            WorldImportFailureKind::UnsupportedFormat,
            format!("unsupported world source path: {}", source_path.display()),
        ))
    }
}

/// 校验并确保 `saves_dir` 存在且为目录。
fn ensure_saves_dir(saves_dir: &Path) -> std::result::Result<(), ImportError> {
    match fs::metadata(saves_dir) {
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err(ImportError::invalid_config(
            WorldImportFailureKind::InvalidDestination,
            format!(
                "saves destination is not a directory: {}",
                saves_dir.display()
            ),
        )),
        Err(err) if err.kind() == ErrorKind::NotFound => {
            fs::create_dir_all(saves_dir).map_err(|source| ImportError::io(saves_dir, source))
        }
        Err(source) => Err(ImportError::io(saves_dir, source)),
    }
}

/// 导入文件夹形式的世界存档（支持单层套壳自动解包）。
fn import_world_directory(
    saves_dir: &Path,
    source_path: &Path,
) -> std::result::Result<WorldSummary, ImportError> {
    let (world_src_dir, raw_name) = resolve_world_source_dir(source_path)?;
    check_no_recursive_containment(saves_dir, source_path, &world_src_dir)?;

    let sanitized_name = sanitize_world_dir_name(&raw_name);
    let dest_dir = allocate_world_dir(saves_dir, &sanitized_name)?;
    let mut guard = CleanupDirGuard::new(dest_dir.clone());

    copy_dir_recursive(&world_src_dir, &dest_dir, 0)?;

    let summary = load_world(&dest_dir).map_err(|core| ImportError {
        kind: classify_load_world_error(&core),
        core,
    })?;
    guard.commit();
    Ok(summary)
}

/// 定位世界根目录：优先当前目录，其次唯一包含 `level.dat` 的直接子目录。
fn resolve_world_source_dir(
    source_path: &Path,
) -> std::result::Result<(PathBuf, String), ImportError> {
    if source_path.join(LEVEL_DAT_FILE_NAME).is_file() {
        let name = source_path
            .file_name()
            .and_then(OsStr::to_str)
            .unwrap_or(DEFAULT_WORLD_DIR_NAME)
            .to_owned();
        return Ok((source_path.to_path_buf(), name));
    }

    let entries = fs::read_dir(source_path).map_err(|err| ImportError::io(source_path, err))?;
    let mut candidates: Vec<PathBuf> = Vec::new();
    for entry_res in entries {
        let entry = entry_res.map_err(|err| ImportError::io(source_path, err))?;
        let file_type = entry
            .file_type()
            .map_err(|err| ImportError::io(&entry.path(), err))?;
        if !file_type.is_dir() {
            continue;
        }
        let child = entry.path();
        if child.join(LEVEL_DAT_FILE_NAME).is_file() {
            candidates.push(child);
        }
    }

    if candidates.len() == 1 {
        let world_dir = candidates.remove(0);
        let name = world_dir
            .file_name()
            .and_then(OsStr::to_str)
            .unwrap_or(DEFAULT_WORLD_DIR_NAME)
            .to_owned();
        return Ok((world_dir, name));
    }

    Err(ImportError::invalid_metadata(
        WorldImportFailureKind::MissingLevelDat,
        format!(
            "missing unique {LEVEL_DAT_FILE_NAME} in {}",
            source_path.display()
        ),
    ))
}

/// 校验目标 `saves_dir` 未位于源目录内部（避免复制自身导致无限递归）。
fn check_no_recursive_containment(
    saves_dir: &Path,
    source_path: &Path,
    world_src_dir: &Path,
) -> std::result::Result<(), ImportError> {
    let canon_saves = fs::canonicalize(saves_dir).map_err(|err| ImportError::io(saves_dir, err))?;
    let canon_world_src =
        fs::canonicalize(world_src_dir).map_err(|err| ImportError::io(world_src_dir, err))?;
    if canon_saves.starts_with(&canon_world_src) {
        return Err(ImportError::invalid_config(
            WorldImportFailureKind::InvalidDestination,
            format!(
                "saves directory {} cannot be inside world source {}",
                saves_dir.display(),
                world_src_dir.display()
            ),
        ));
    }
    if world_src_dir != source_path {
        let canon_source =
            fs::canonicalize(source_path).map_err(|err| ImportError::io(source_path, err))?;
        if canon_saves.starts_with(&canon_source) {
            return Err(ImportError::invalid_config(
                WorldImportFailureKind::InvalidDestination,
                format!(
                    "saves directory {} cannot be inside source {}",
                    saves_dir.display(),
                    source_path.display()
                ),
            ));
        }
    }
    Ok(())
}

/// 递归复制普通文件与子目录（跳过符号链接与其他特殊文件）。
fn copy_dir_recursive(
    src_dir: &Path,
    dst_dir: &Path,
    depth: usize,
) -> std::result::Result<(), ImportError> {
    if depth > MAX_COPY_DEPTH {
        return Err(ImportError::invalid_config(
            WorldImportFailureKind::InvalidDestination,
            format!(
                "world directory nesting exceeds max depth {MAX_COPY_DEPTH}: {}",
                src_dir.display()
            ),
        ));
    }

    let entries = fs::read_dir(src_dir).map_err(|err| ImportError::io(src_dir, err))?;
    for entry_res in entries {
        let entry = entry_res.map_err(|err| ImportError::io(src_dir, err))?;
        let src_path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|err| ImportError::io(&src_path, err))?;
        if file_type.is_symlink() {
            continue;
        }
        let dst_path = dst_dir.join(entry.file_name());
        if file_type.is_dir() {
            fs::create_dir_all(&dst_path).map_err(|err| ImportError::io(&dst_path, err))?;
            copy_dir_recursive(&src_path, &dst_path, depth + 1)?;
        } else if file_type.is_file() {
            fs::copy(&src_path, &dst_path).map_err(|err| ImportError::io(&dst_path, err))?;
        }
    }
    Ok(())
}

/// 导入 `.zip` 压缩包形式的世界存档。
fn import_world_zip(
    saves_dir: &Path,
    archive_path: &Path,
) -> std::result::Result<WorldSummary, ImportError> {
    let file = File::open(archive_path).map_err(|err| ImportError::io(archive_path, err))?;
    let mut archive = ZipArchive::new(file).map_err(|err| {
        ImportError::invalid_metadata(
            WorldImportFailureKind::InvalidArchive,
            format!(
                "failed to open zip archive {}: {err}",
                archive_path.display()
            ),
        )
    })?;

    let plan = scan_zip_archive(&mut archive, archive_path)?;
    let sanitized_name = sanitize_world_dir_name(&plan.raw_world_name);
    let dest_dir = allocate_world_dir(saves_dir, &sanitized_name)?;
    let mut guard = CleanupDirGuard::new(dest_dir.clone());

    extract_zip_archive(&mut archive, &plan, &dest_dir, archive_path)?;

    let summary = load_world(&dest_dir).map_err(|core| ImportError {
        kind: classify_load_world_error(&core),
        core,
    })?;
    guard.commit();
    Ok(summary)
}

/// 预扫描 ZIP 归档：校验路径安全、条目数上限、声明总大小上限，并定位唯一 `level.dat`。
fn scan_zip_archive(
    archive: &mut ZipArchive<File>,
    archive_path: &Path,
) -> std::result::Result<ZipImportPlan, ImportError> {
    let entry_count = archive.len();
    if entry_count > MAX_ARCHIVE_ENTRIES {
        return Err(ImportError::invalid_config(
            WorldImportFailureKind::ArchiveTooLarge,
            format!(
                "zip archive {} exceeds max entry count {MAX_ARCHIVE_ENTRIES}: {entry_count}",
                archive_path.display()
            ),
        ));
    }

    let mut declared_total: u64 = 0;
    let mut level_dat_parents: BTreeSet<PathBuf> = BTreeSet::new();
    let mut normalized_paths: Vec<Option<PathBuf>> = Vec::with_capacity(entry_count);

    for idx in 0..entry_count {
        let entry = archive.by_index_raw(idx).map_err(|err| {
            ImportError::invalid_metadata(
                WorldImportFailureKind::InvalidArchive,
                format!(
                    "failed to inspect zip entry #{idx} in {}: {err}",
                    archive_path.display()
                ),
            )
        })?;
        let raw_name = entry.name().map_err(|err| {
            ImportError::invalid_metadata(
                WorldImportFailureKind::InvalidArchive,
                format!(
                    "invalid zip entry name #{idx} in {}: {err}",
                    archive_path.display()
                ),
            )
        })?;
        let is_dir = entry.is_dir();
        let is_symlink = is_zip_symlink(&entry);
        let rel_opt = normalize_zip_entry_path(raw_name.as_ref(), is_dir)?;

        if is_symlink {
            normalized_paths.push(None);
            continue;
        }

        declared_total = declared_total.checked_add(entry.size()).ok_or_else(|| {
            ImportError::invalid_config(
                WorldImportFailureKind::ArchiveTooLarge,
                format!(
                    "zip archive {} uncompressed size overflow",
                    archive_path.display()
                ),
            )
        })?;
        if declared_total > MAX_ARCHIVE_UNCOMPRESSED_BYTES {
            return Err(ImportError::invalid_config(
                WorldImportFailureKind::ArchiveTooLarge,
                format!(
                    "zip archive {} exceeds max uncompressed size {MAX_ARCHIVE_UNCOMPRESSED_BYTES}",
                    archive_path.display()
                ),
            ));
        }

        if !is_dir
            && let Some(ref rel) = rel_opt
            && rel.file_name() == Some(OsStr::new(LEVEL_DAT_FILE_NAME))
        {
            let parent = rel.parent().unwrap_or_else(|| Path::new("")).to_path_buf();
            level_dat_parents.insert(parent);
        }

        normalized_paths.push(rel_opt);
    }

    let (strip_prefix, raw_world_name) = resolve_zip_world_root(&level_dat_parents, archive_path)?;

    Ok(ZipImportPlan {
        strip_prefix,
        raw_world_name,
        normalized_paths,
    })
}

/// 根据预扫描发现的 `level.dat` 位置确定需剥离前缀与默认世界名。
fn resolve_zip_world_root(
    level_dat_parents: &BTreeSet<PathBuf>,
    archive_path: &Path,
) -> std::result::Result<(Option<PathBuf>, String), ImportError> {
    if level_dat_parents.contains(Path::new("")) {
        let name = archive_path
            .file_stem()
            .and_then(OsStr::to_str)
            .unwrap_or(DEFAULT_WORLD_DIR_NAME)
            .to_owned();
        return Ok((None, name));
    }

    if level_dat_parents.len() == 1
        && let Some(prefix) = level_dat_parents.iter().next()
    {
        let name = prefix
            .file_name()
            .and_then(OsStr::to_str)
            .unwrap_or(DEFAULT_WORLD_DIR_NAME)
            .to_owned();
        return Ok((Some(prefix.clone()), name));
    }

    Err(ImportError::invalid_metadata(
        WorldImportFailureKind::MissingLevelDat,
        format!(
            "missing unique {LEVEL_DAT_FILE_NAME} in archive {}",
            archive_path.display()
        ),
    ))
}

/// 按预扫描计划将 ZIP 归档安全流式解压至目标目录，并在读取时以 `take` 防御 Zip Bomb。
fn extract_zip_archive(
    archive: &mut ZipArchive<File>,
    plan: &ZipImportPlan,
    dest_dir: &Path,
    archive_path: &Path,
) -> std::result::Result<(), ImportError> {
    let mut total_written: u64 = 0;

    for (idx, rel_opt) in plan.normalized_paths.iter().enumerate() {
        let Some(rel) = rel_opt else {
            continue;
        };
        let target_rel = match plan.strip_prefix.as_deref() {
            Some(prefix) => match rel.strip_prefix(prefix) {
                Ok(rest) if !rest.as_os_str().is_empty() => rest,
                _ => continue,
            },
            None => rel.as_path(),
        };

        let entry = archive.by_index(idx).map_err(|err| {
            ImportError::invalid_metadata(
                WorldImportFailureKind::InvalidArchive,
                format!(
                    "failed to read zip entry #{idx} in {}: {err}",
                    archive_path.display()
                ),
            )
        })?;
        if is_zip_symlink(&entry) {
            continue;
        }

        let out_path = dest_dir.join(target_rel);
        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(|err| ImportError::io(&out_path, err))?;
            continue;
        }

        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|err| ImportError::io(parent, err))?;
        }

        let remaining = MAX_ARCHIVE_UNCOMPRESSED_BYTES.saturating_sub(total_written);
        let mut limited = entry.take(remaining.saturating_add(1));
        let mut out_file =
            File::create(&out_path).map_err(|err| ImportError::io(&out_path, err))?;
        let written =
            io::copy(&mut limited, &mut out_file).map_err(|err| ImportError::io(&out_path, err))?;
        if written > remaining {
            return Err(ImportError::invalid_config(
                WorldImportFailureKind::ArchiveTooLarge,
                format!(
                    "zip archive {} actual uncompressed size exceeds {MAX_ARCHIVE_UNCOMPRESSED_BYTES}",
                    archive_path.display()
                ),
            ));
        }
        total_written = total_written.saturating_add(written);
    }

    Ok(())
}

/// 校验并规范化 ZIP 条目路径，拦截空路径、绝对路径、盘符前缀、`..` 与控制字符。
fn normalize_zip_entry_path(
    raw: &str,
    is_dir: bool,
) -> std::result::Result<Option<PathBuf>, ImportError> {
    if raw.is_empty() || raw.chars().any(char::is_control) {
        return Err(ImportError::invalid_config(
            WorldImportFailureKind::UnsafeArchivePath,
            format!("unsafe zip entry path: '{raw}'"),
        ));
    }

    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(ImportError::invalid_config(
            WorldImportFailureKind::UnsafeArchivePath,
            format!("absolute zip entry path is forbidden: '{raw}'"),
        ));
    }

    let mut trimmed = normalized.as_str();
    while let Some(rest) = trimmed.strip_prefix("./") {
        trimmed = rest;
    }
    if is_dir {
        trimmed = trimmed.trim_end_matches('/');
    }
    if trimmed.is_empty() || trimmed == "." {
        if is_dir {
            return Ok(None);
        }
        return Err(ImportError::invalid_config(
            WorldImportFailureKind::UnsafeArchivePath,
            format!("unsafe zip entry path: '{raw}'"),
        ));
    }

    let clean = validate_relative_path(trimmed).map_err(|err| ImportError {
        kind: WorldImportFailureKind::UnsafeArchivePath,
        core: err,
    })?;
    Ok(Some(clean))
}

/// 判断 ZIP 条目是否为 Unix 符号链接。
fn is_zip_symlink<R: Read>(entry: &ZipFile<'_, R>) -> bool {
    entry.is_symlink()
        || entry
            .unix_mode()
            .is_some_and(|mode| (mode & 0o170000) == 0o120000)
}

/// 清洗世界目录名称，替换非法字符与控制字符，空串或保留名回退为 `"world"`。
fn sanitize_world_dir_name(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len().min(MAX_WORLD_DIR_NAME_CHARS));
    for ch in raw.chars() {
        let mapped = if ch.is_control()
            || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        {
            '_'
        } else {
            ch
        };
        cleaned.push(mapped);
        if cleaned.chars().count() >= MAX_WORLD_DIR_NAME_CHARS {
            break;
        }
    }

    let mut trimmed = cleaned.trim().trim_matches('.').trim().to_owned();
    while trimmed.contains("..") {
        trimmed = trimmed.replace("..", "_");
    }

    let final_name = trimmed.trim().trim_end_matches('.').trim();
    if final_name.is_empty() || validate_safe_id("world_folder", final_name).is_err() {
        DEFAULT_WORLD_DIR_NAME.to_owned()
    } else {
        final_name.to_owned()
    }
}

/// 在 `saves_dir` 下原子创建不冲突的世界目录（同名冲突依次尝试 `<name> (2)`、`<name> (3)`...）。
fn allocate_world_dir(
    saves_dir: &Path,
    base_name: &str,
) -> std::result::Result<PathBuf, ImportError> {
    let first = saves_dir.join(base_name);
    match fs::create_dir(&first) {
        Ok(()) => return Ok(first),
        Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
        Err(err) => return Err(ImportError::io(&first, err)),
    }

    for suffix in 2..=MAX_DUPLICATE_SUFFIX {
        let candidate = saves_dir.join(format!("{base_name} ({suffix})"));
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
            Err(err) => return Err(ImportError::io(&candidate, err)),
        }
    }

    Err(ImportError::invalid_config(
        WorldImportFailureKind::InvalidDestination,
        format!("failed to allocate unique world directory for '{base_name}'"),
    ))
}

/// 将 `load_world` 阶段返回的 [`CoreError`] 映射为导入失败分类。
fn classify_load_world_error(err: &CoreError) -> WorldImportFailureKind {
    match err {
        CoreError::Io { .. } => WorldImportFailureKind::Io,
        _ => WorldImportFailureKind::MissingLevelDat,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/instance/world/import.rs"]
mod tests;
