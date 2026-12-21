//! 跨平台系统 Java 探测器、候选去重排序与 Minecraft 版本匹配契约。

use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::error::{CoreError, Result};
use crate::java::model::{JavaArch, JavaDetector, JavaInstallation};
use crate::java::version::inspect_java_executable;

/// 当前平台标准 `java` 可执行文件名。
#[cfg(windows)]
const JAVA_EXECUTABLE_NAME: &str = "java.exe";

/// 当前平台标准 `java` 可执行文件名。
#[cfg(not(windows))]
const JAVA_EXECUTABLE_NAME: &str = "java";

/// 根据 Minecraft 版本元数据中的 `javaVersion.majorVersion` 计算所需 Java 主版本号。
///
/// 缺失该字段的早期 Minecraft 版本默认要求 Java 8。
pub const fn required_java_major_for_version(java_version_major: Option<u32>) -> u32 {
    match java_version_major {
        Some(major) => major,
        None => 8,
    }
}

/// 从已探测的 Java 列表中为目标 Minecraft 主版本选择最优兼容运行时。
///
/// 匹配规则：
/// 1. 优先精确匹配 `major_version == required_major`（宿主架构优先、原始版本降序、路径升序）；
/// 2. 若无精确匹配：
///    - 当 `required_major == 8` 时严禁使用高版本回退，直接返回 [`CoreError::JavaVersionMismatch`]；
///    - 当 `required_major > 8` 时，在 `major_version > required_major` 中选择主版本最接近
///      `required_major`（最小兼容高版本）的运行时；
/// 3. 若仍无兼容项，返回 [`CoreError::JavaVersionMismatch`]（空列表时 `found = 0`，非空时取最高主版本）。
pub fn select_java_for_version(
    installations: &[JavaInstallation],
    required_major: u32,
) -> Result<&JavaInstallation> {
    let host_arch = JavaArch::current_host();

    if let Some(exact) = installations
        .iter()
        .filter(|item| item.major_version == required_major)
        .min_by(|a, b| compare_within_same_major(a, b, host_arch))
    {
        return Ok(exact);
    }

    if required_major > 8
        && let Some(compatible) = installations
            .iter()
            .filter(|item| item.major_version > required_major)
            .min_by(|a, b| {
                a.major_version
                    .cmp(&b.major_version)
                    .then_with(|| compare_within_same_major(a, b, host_arch))
            })
    {
        return Ok(compatible);
    }

    let found = installations
        .iter()
        .map(|item| item.major_version)
        .max()
        .unwrap_or(0);
    Err(CoreError::JavaVersionMismatch {
        required: required_major,
        found,
    })
}

/// 对探测到的 Java 列表按规范化路径去重并排序。
///
/// 排序优先级：主版本降序 -> 宿主架构匹配优先 -> 原始版本字符串降序 -> 路径升序。
pub fn deduplicate_and_sort(installations: Vec<JavaInstallation>) -> Vec<JavaInstallation> {
    let host_arch = JavaArch::current_host();
    let mut seen = HashSet::new();
    let mut unique = Vec::with_capacity(installations.len());

    for item in installations {
        let key = normalize_dedup_key(&item.executable);
        if seen.insert(key) {
            unique.push(item);
        }
    }

    unique.sort_by(|a, b| {
        b.major_version
            .cmp(&a.major_version)
            .then_with(|| compare_within_same_major(a, b, host_arch))
    });
    unique
}

/// 跨平台系统 Java 探测器。
///
/// 合并 `JAVA_HOME`、`PATH` 与平台特定安装位置（Windows 注册表与常见目录、Unix 常见 JVM 目录），
/// 对候选路径去重后优先通过 `release` 文件、回退 `java -version` 完成解析。
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemJavaDetector;

impl JavaDetector for SystemJavaDetector {
    fn detect(&self) -> Result<Vec<JavaInstallation>> {
        let candidates = collect_all_candidate_executables();
        let mut seen = HashSet::new();
        let mut installations = Vec::new();

        for path in candidates {
            let key = normalize_dedup_key(&path);
            if !seen.insert(key) {
                continue;
            }
            if let Some(installation) = inspect_java_executable(&path) {
                installations.push(installation);
            }
        }

        Ok(deduplicate_and_sort(installations))
    }
}

/// 汇总 `JAVA_HOME`、`PATH` 与当前平台的候选可执行文件路径。
fn collect_all_candidate_executables() -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    if let Some(java_home) = std::env::var_os("JAVA_HOME").map(PathBuf::from) {
        let from_home = java_home.join("bin").join(JAVA_EXECUTABLE_NAME);
        if from_home.is_file() {
            candidates.push(from_home);
        }
    }

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(JAVA_EXECUTABLE_NAME);
            if candidate.is_file() {
                candidates.push(candidate);
            }
        }
    }

    #[cfg(windows)]
    candidates.extend(crate::java::windows::collect_candidate_executables());

    #[cfg(unix)]
    candidates.extend(crate::java::unix::collect_candidate_executables());

    candidates
}

/// 在相同主版本内比较两个 Java 的优先级（更优者排前）。
fn compare_within_same_major(
    a: &JavaInstallation,
    b: &JavaInstallation,
    host_arch: JavaArch,
) -> Ordering {
    let a_is_host = a.arch == host_arch;
    let b_is_host = b.arch == host_arch;

    b_is_host
        .cmp(&a_is_host)
        .then_with(|| b.raw_version.cmp(&a.raw_version))
        .then_with(|| a.executable.cmp(&b.executable))
}

/// 生成用于去重的规范化路径键（Windows 下大小写不敏感并统一分隔符）。
fn normalize_dedup_key(path: &Path) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let raw = resolved.to_string_lossy();

    #[cfg(windows)]
    {
        let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
        stripped.replace('/', "\\").to_ascii_lowercase()
    }

    #[cfg(not(windows))]
    {
        raw.into_owned()
    }
}
