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

#[cfg(test)]
mod tests {
    use super::*;

    fn make_java(path: &str, major: u32, raw: &str, arch: JavaArch) -> JavaInstallation {
        JavaInstallation {
            executable: PathBuf::from(path),
            raw_version: raw.to_owned(),
            major_version: major,
            vendor: Some("Eclipse Adoptium".to_owned()),
            arch,
        }
    }

    #[test]
    fn maps_required_java_major_defaults_to_8() {
        assert_eq!(required_java_major_for_version(None), 8);
        assert_eq!(required_java_major_for_version(Some(8)), 8);
        assert_eq!(required_java_major_for_version(Some(17)), 17);
        assert_eq!(required_java_major_for_version(Some(21)), 21);
    }

    #[test]
    fn deduplicates_and_sorts_by_major_arch_version_and_path() {
        let host = JavaArch::current_host();
        let non_host = if host == JavaArch::X64 {
            JavaArch::X86
        } else {
            JavaArch::X64
        };

        let input = vec![
            make_java("/opt/java/8/bin/java", 8, "1.8.0_402", host),
            make_java("/opt/java/21-nonhost/bin/java", 21, "21.0.5", non_host),
            make_java("/opt/java/21-b/bin/java", 21, "21.0.4", host),
            make_java("/opt/java/21-a/bin/java", 21, "21.0.4", host),
            make_java("/opt/java/21-a/bin/java", 21, "21.0.4", host),
            make_java("/opt/java/21-new/bin/java", 21, "21.0.5", host),
            make_java("/opt/java/17/bin/java", 17, "17.0.12", host),
        ];

        let sorted = deduplicate_and_sort(input);
        let paths: Vec<&str> = sorted
            .iter()
            .filter_map(|item| item.executable.to_str())
            .collect();

        assert_eq!(
            paths,
            vec![
                "/opt/java/21-new/bin/java",
                "/opt/java/21-a/bin/java",
                "/opt/java/21-b/bin/java",
                "/opt/java/21-nonhost/bin/java",
                "/opt/java/17/bin/java",
                "/opt/java/8/bin/java",
            ]
        );
    }

    #[cfg(windows)]
    #[test]
    fn deduplicates_windows_paths_case_insensitively() {
        let host = JavaArch::current_host();
        let input = vec![
            make_java(
                r"C:\Program Files\Java\jdk-21\bin\java.exe",
                21,
                "21.0.4",
                host,
            ),
            make_java(
                r"c:/program files/java/jdk-21/bin/java.exe",
                21,
                "21.0.4",
                host,
            ),
        ];

        let sorted = deduplicate_and_sort(input);
        assert_eq!(sorted.len(), 1);
    }

    #[test]
    fn selects_java_for_mc_1_8_9_strictly_requiring_java_8() {
        let host = JavaArch::current_host();
        let only_modern = vec![
            make_java("/jdks/17/bin/java", 17, "17.0.12", host),
            make_java("/jdks/21/bin/java", 21, "21.0.4", host),
        ];

        assert!(matches!(
            select_java_for_version(&only_modern, 8),
            Err(CoreError::JavaVersionMismatch {
                required: 8,
                found: 21
            })
        ));

        let with_java8 = vec![
            make_java("/jdks/8/bin/java", 8, "1.8.0_402", host),
            make_java("/jdks/17/bin/java", 17, "17.0.12", host),
            make_java("/jdks/21/bin/java", 21, "21.0.4", host),
        ];

        let selected = select_java_for_version(&with_java8, 8);
        assert!(selected.is_ok());
        if let Ok(java) = selected {
            assert_eq!(java.major_version, 8);
        }
    }

    #[test]
    fn selects_java_for_mc_1_17_to_1_20_4_with_controlled_fallback() {
        let host = JavaArch::current_host();

        // 有 Java 17 时优先精确匹配 Java 17
        let with_17_and_21 = vec![
            make_java("/jdks/17/bin/java", 17, "17.0.12", host),
            make_java("/jdks/21/bin/java", 21, "21.0.4", host),
        ];
        let exact = select_java_for_version(&with_17_and_21, 17);
        assert!(exact.is_ok());
        if let Ok(java) = exact {
            assert_eq!(java.major_version, 17);
        }

        // 无 Java 17 但有 21 和 22 时，选择最小兼容高版本（21）
        let only_higher = vec![
            make_java("/jdks/22/bin/java", 22, "22.0.1", host),
            make_java("/jdks/21/bin/java", 21, "21.0.4", host),
        ];
        let fallback = select_java_for_version(&only_higher, 17);
        assert!(fallback.is_ok());
        if let Ok(java) = fallback {
            assert_eq!(java.major_version, 21);
        }

        // 仅有 Java 8 时拒绝
        let only_8 = vec![make_java("/jdks/8/bin/java", 8, "1.8.0_402", host)];
        assert!(matches!(
            select_java_for_version(&only_8, 17),
            Err(CoreError::JavaVersionMismatch {
                required: 17,
                found: 8
            })
        ));
    }

    #[test]
    fn selects_java_for_mc_1_21_and_rejects_empty_list() {
        let host = JavaArch::current_host();

        // 仅有 Java 17 时拒绝 Java 21 要求
        let only_17 = vec![make_java("/jdks/17/bin/java", 17, "17.0.12", host)];
        assert!(matches!(
            select_java_for_version(&only_17, 21),
            Err(CoreError::JavaVersionMismatch {
                required: 21,
                found: 17
            })
        ));

        // 有 Java 21 时精确选中 21
        let with_21 = vec![
            make_java("/jdks/17/bin/java", 17, "17.0.12", host),
            make_java("/jdks/21/bin/java", 21, "21.0.4", host),
        ];
        let selected = select_java_for_version(&with_21, 21);
        assert!(selected.is_ok());
        if let Ok(java) = selected {
            assert_eq!(java.major_version, 21);
        }

        // 空列表时拒绝且 found = 0
        assert!(matches!(
            select_java_for_version(&[], 21),
            Err(CoreError::JavaVersionMismatch {
                required: 21,
                found: 0
            })
        ));
    }
}
