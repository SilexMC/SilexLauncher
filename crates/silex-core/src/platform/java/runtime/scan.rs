//! 托管 Java 运行时目录扫描、路径判定与安全卸载。

use std::path::{Component, Path, PathBuf};

use crate::error::{CoreError, Result};
use crate::platform::java::detect::{SystemJavaDetector, deduplicate_and_sort};
use crate::platform::java::model::{JavaDetector, JavaInstallation};
use crate::platform::java::version::inspect_java_executable;

/// 当前平台标准 `java` 可执行文件名。
#[cfg(windows)]
const JAVA_EXECUTABLE_NAME: &str = "java.exe";

/// 当前平台标准 `java` 可执行文件名。
#[cfg(not(windows))]
const JAVA_EXECUTABLE_NAME: &str = "java";

/// 在指定运行时根目录中探测 `java` 可执行文件。
///
/// 同时兼容标准布局 `<root>/bin/java(.exe)`、macOS 捆绑包布局 `<root>/Contents/Home/bin/java`，
/// 以及压缩包保留单层顶层目录时的 `<root>/<subdir>/bin/java(.exe)` 与 `<root>/<subdir>/Contents/Home/bin/java`。
pub fn find_java_executable_in_dir(dir: &Path) -> Option<PathBuf> {
    if let Some(found) = check_direct_java_root(dir) {
        return Some(found);
    }

    let entries = std::fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            subdirs.push(path);
        }
    }
    if subdirs.len() == 1
        && let Some(found) = check_direct_java_root(&subdirs[0])
    {
        return Some(found);
    }
    None
}

fn check_direct_java_root(root: &Path) -> Option<PathBuf> {
    let direct = root.join("bin").join(JAVA_EXECUTABLE_NAME);
    if direct.is_file() {
        return Some(direct);
    }
    let macos = root
        .join("Contents")
        .join("Home")
        .join("bin")
        .join(JAVA_EXECUTABLE_NAME);
    if macos.is_file() {
        return Some(macos);
    }
    None
}

/// 扫描托管运行时目录（`<silex_root>/shared/runtimes`）下已就绪的 Java 运行时。
///
/// 自动跳过 `.staging` / `.part` 等未完成临时目录。
pub fn scan_managed_runtimes(runtimes_dir: &Path) -> Vec<JavaInstallation> {
    let Ok(entries) = std::fs::read_dir(runtimes_dir) else {
        return Vec::new();
    };

    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.ends_with(".staging")
            || name_str.ends_with(".part")
            || name_str.starts_with('.')
        {
            continue;
        }
        if let Some(exec) = find_java_executable_in_dir(&path)
            && let Some(install) = inspect_java_executable(&exec)
        {
            found.push(install);
        }
    }

    deduplicate_and_sort(found)
}

/// 联合扫描托管运行时目录与系统默认安装位置，去重并按版本优先级排序返回。
pub fn detect_all_javas(runtimes_dir: &Path) -> Result<Vec<JavaInstallation>> {
    let mut all = scan_managed_runtimes(runtimes_dir);
    all.extend(SystemJavaDetector.detect()?);
    Ok(deduplicate_and_sort(all))
}

/// 判断给定 Java 可执行文件路径是否位于托管运行时目录内。
pub fn is_managed_runtime_path(runtimes_dir: &Path, executable: &Path) -> bool {
    let Ok(base) = std::fs::canonicalize(runtimes_dir) else {
        return false;
    };
    let Ok(exec) = std::fs::canonicalize(executable) else {
        return false;
    };
    exec.starts_with(&base)
}

/// 安全移除托管运行时目录中对应 `executable` 所属的整套运行时子目录。
///
/// 仅当目标路径严格位于 `runtimes_dir` 内时才允许删除，返回 `Ok(true)` 表示已删除，
/// `Ok(false)` 表示该路径不属于托管目录。
pub fn remove_managed_runtime(runtimes_dir: &Path, executable: &Path) -> Result<bool> {
    let Ok(base) = std::fs::canonicalize(runtimes_dir) else {
        return Ok(false);
    };
    let Ok(exec) = std::fs::canonicalize(executable) else {
        return Ok(false);
    };
    let Ok(rel) = exec.strip_prefix(&base) else {
        return Ok(false);
    };
    let Some(Component::Normal(top_dir_name)) = rel.components().next() else {
        return Ok(false);
    };
    let target_dir = base.join(top_dir_name);
    if target_dir.is_dir() {
        std::fs::remove_dir_all(&target_dir).map_err(|source| CoreError::Io {
            path: target_dir,
            source,
        })?;
        return Ok(true);
    }
    Ok(false)
}
