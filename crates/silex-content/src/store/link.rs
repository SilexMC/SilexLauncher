//! 跨平台硬链接原语、只读保护与 `.disabled` 启停切换。

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use uuid::Uuid;

use crate::error::{ContentError, Result};
use crate::store::model::LinkMode;

/// 资源禁用状态使用的标准文件后缀。
pub(crate) const DISABLED_SUFFIX: &str = ".disabled";

/// 设置或取消文件的操作系统只读属性。
pub(crate) fn set_readonly(path: &Path, readonly: bool) -> Result<()> {
    let metadata = fs::metadata(path).map_err(|source| ContentError::io(path, source))?;
    let mut permissions = metadata.permissions();
    if permissions.readonly() != readonly {
        permissions.set_readonly(readonly);
        fs::set_permissions(path, permissions).map_err(|source| ContentError::io(path, source))?;
    }
    Ok(())
}

/// 将全局仓库中的只读 blob 链接至目标实例路径。
///
/// 同卷优先调用 `std::fs::hard_link` 实现零双倍空间；若跨卷或底层文件系统不支持硬链接，
/// 自动回退为临时文件原子复制并返回 [`LinkMode::CopiedFallback`]。
/// 链接完成后会保持 `blob_path` 处于只读保护状态，防止原地误改污染共享资产。
pub(crate) fn link_blob_to_target(blob_path: &Path, target_path: &Path) -> Result<LinkMode> {
    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent).map_err(|source| ContentError::io(parent, source))?;
    }

    if path_exists_or_symlink(target_path) {
        unlink_resource(target_path, Some(blob_path))?;
    }

    match fs::hard_link(blob_path, target_path) {
        Ok(()) => {
            set_readonly(blob_path, true)?;
            Ok(LinkMode::HardLink)
        }
        Err(err) if is_cross_device_or_unsupported(&err) => {
            copy_atomically(blob_path, target_path)?;
            set_readonly(blob_path, true)?;
            Ok(LinkMode::CopiedFallback)
        }
        Err(source) => Err(ContentError::io(target_path, source)),
    }
}

/// 判断目标路径当前是否处于 `.disabled` 禁用状态。
pub(crate) fn is_disabled_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with(DISABLED_SUFFIX))
}

/// 切换实例内资源文件的启用/禁用状态（增删 `.disabled` 后缀），返回切换后的路径。
///
/// 若当前状态已与 `enabled` 一致则幂等返回原路径，不触发多余磁盘操作。
pub(crate) fn toggle_disabled(path: &Path, enabled: bool) -> Result<PathBuf> {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| ContentError::InvalidMetadata {
            detail: format!("path has no valid utf-8 file name: {}", path.display()),
        })?;

    let is_currently_disabled = file_name.ends_with(DISABLED_SUFFIX);
    if enabled && !is_currently_disabled {
        return Ok(path.to_path_buf());
    }
    if !enabled && is_currently_disabled {
        return Ok(path.to_path_buf());
    }

    let next_name = if enabled {
        file_name
            .strip_suffix(DISABLED_SUFFIX)
            .unwrap_or(file_name)
            .to_owned()
    } else {
        format!("{file_name}{DISABLED_SUFFIX}")
    };

    let target_path = path.with_file_name(next_name);
    fs::rename(path, &target_path).map_err(|source| ContentError::io(path, source))?;
    Ok(target_path)
}

/// 安全移除实例目录内的资源文件（解除硬链接或删除副本）。
///
/// 在 Windows NTFS 上删除带只读属性的硬链接前需要先临时移除只读标记；
/// 若传入了 `preserve_readonly_blob` 且对应 blob 仍存在，会在解除链接后恢复其只读保护。
pub(crate) fn unlink_resource(
    target_path: &Path,
    preserve_readonly_blob: Option<&Path>,
) -> Result<bool> {
    if !path_exists_or_symlink(target_path) {
        return Ok(false);
    }

    remove_file_forcing_writable(target_path)?;

    if let Some(blob_path) = preserve_readonly_blob
        && blob_path.exists()
    {
        set_readonly(blob_path, true)?;
    }

    Ok(true)
}

/// 删除可能带有只读属性的普通文件（Windows 兼容）。
pub(crate) fn remove_file_forcing_writable(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
            set_readonly(path, false)?;
            fs::remove_file(path).map_err(|source| ContentError::io(path, source))
        }
        Err(source) => Err(ContentError::io(path, source)),
    }
}

/// 将源文件通过同目录临时文件原子复制到目标路径。
///
/// 使用可写句柄流式写入并调用 `sync_all`，避免 Windows 上 `fs::copy` 继承只读属性后
/// 对只读句柄调用 `FlushFileBuffers` 触发 `ERROR_ACCESS_DENIED`。
fn copy_atomically(source_path: &Path, target_path: &Path) -> Result<()> {
    let parent = target_path.parent().unwrap_or_else(|| Path::new("."));
    let temp_path = parent.join(format!(".silex-copy-{}.tmp", Uuid::new_v4()));

    let copy_result = (|| -> Result<()> {
        let mut src =
            File::open(source_path).map_err(|source| ContentError::io(source_path, source))?;
        let mut dst =
            File::create(&temp_path).map_err(|source| ContentError::io(&temp_path, source))?;
        io::copy(&mut src, &mut dst).map_err(|source| ContentError::io(&temp_path, source))?;
        dst.flush()
            .map_err(|source| ContentError::io(&temp_path, source))?;
        dst.sync_all()
            .map_err(|source| ContentError::io(&temp_path, source))?;
        drop(dst);
        fs::rename(&temp_path, target_path)
            .map_err(|source| ContentError::io(target_path, source))?;
        Ok(())
    })();

    if copy_result.is_err() {
        let _ = remove_file_forcing_writable(&temp_path);
    }

    copy_result
}

/// 判断硬链接错误是否源于跨设备/跨卷或底层文件系统不支持硬链接。
fn is_cross_device_or_unsupported(err: &std::io::Error) -> bool {
    if matches!(
        err.kind(),
        ErrorKind::CrossesDevices | ErrorKind::Unsupported
    ) {
        return true;
    }

    #[cfg(windows)]
    {
        // ERROR_INVALID_FUNCTION (1)、ERROR_NOT_SAME_DEVICE (17)、ERROR_NOT_SUPPORTED (50)
        matches!(err.raw_os_error(), Some(1 | 17 | 50))
    }

    #[cfg(not(windows))]
    {
        false
    }
}

/// 检查路径是否存在（包含坏符号链接，避免误判）。
fn path_exists_or_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}
