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
/// 1. 优先精确匹配 `major_version == required_major`（宿主架构优先、结构化版本降序、路径升序）；
/// 2. 若无精确匹配：
///    - 当 `required_major == 8` 时严禁使用高版本回退，直接返回 [`CoreError::JavaVersionMismatch`]；
///    - 当 `required_major > 8` 时，在 `major_version > required_major` 中选择主版本最接近
///      `required_major`（最小兼容高版本）的运行时；
/// 3. 若未检测到任何 Java，返回 [`CoreError::NoCompatibleJava`]；若已有 Java 但均不兼容，
///    返回 [`CoreError::JavaVersionMismatch`]（`found` 取已检测到 Java 的最高主版本）。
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

    let Some(found) = installations.iter().map(|item| item.major_version).max() else {
        return Err(CoreError::NoCompatibleJava {
            required: required_major,
        });
    };
    Err(CoreError::JavaVersionMismatch {
        required: required_major,
        found,
    })
}

/// 对探测到的 Java 列表按规范化路径去重并排序。
///
/// 排序优先级：主版本降序 -> 宿主架构匹配优先 -> 结构化版本降序 -> 路径升序。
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
        } else {
            let from_jre = java_home.join("jre").join("bin").join(JAVA_EXECUTABLE_NAME);
            if from_jre.is_file() {
                candidates.push(from_jre);
            }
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
        .then_with(|| compare_java_versions(&b.raw_version, &a.raw_version))
        .then_with(|| a.executable.cmp(&b.executable))
}

/// 结构化 Java 版本比较键（用于同主版本内的确定性数值排序）。
#[derive(Debug, PartialEq, Eq)]
struct ParsedJavaVersion {
    core: Vec<u64>,
    prerelease: Option<Vec<VersionToken>>,
    build: u64,
}

/// 预发布标识拆解后的自然排序词元。
#[derive(Debug, PartialEq, Eq)]
enum VersionToken {
    Num(u64),
    Text(String),
}

impl Ord for VersionToken {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Num(a), Self::Num(b)) => a.cmp(b),
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
            // 数值标识优先级低于文本标识，确保全序且符合 SemVer 惯例。
            (Self::Num(_), Self::Text(_)) => Ordering::Less,
            (Self::Text(_), Self::Num(_)) => Ordering::Greater,
        }
    }
}

impl PartialOrd for VersionToken {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// 比较两个 Java 版本字符串的新旧顺序（返回值 `Greater` 表示 `a` 更新）。
///
/// 排序规则：
/// 1. 解析主/次/补丁/更新数值段（兼容 `1.8.0_402` 与 `8.0.402` 归一化，缺失尾段按 `0` 处理）；
/// 2. 稳定版优先于预发布版（`-ea`、`-rc`、`-beta`、`-alpha` 等，排除 `-bN` 构建号）；
/// 3. 同为预发布版时按自然词元顺序比较；
/// 4. 比较 `+build` 或 `-bN` 构建号数值；
/// 5. 最终以原始字符串作确定性全序兜底。
fn compare_java_versions(a: &str, b: &str) -> Ordering {
    let ordering = match (parse_structured_version(a), parse_structured_version(b)) {
        (Some(pa), Some(pb)) => pa
            .core
            .cmp(&pb.core)
            .then_with(|| pa.prerelease.is_none().cmp(&pb.prerelease.is_none()))
            .then_with(|| match (&pa.prerelease, &pb.prerelease) {
                (Some(ta), Some(tb)) => ta.cmp(tb),
                _ => Ordering::Equal,
            })
            .then_with(|| pa.build.cmp(&pb.build)),
        (Some(_), None) => Ordering::Greater,
        (None, Some(_)) => Ordering::Less,
        (None, None) => Ordering::Equal,
    };

    ordering.then_with(|| a.cmp(b))
}

/// 解析 Java 版本字符串为结构化比较键。
fn parse_structured_version(raw: &str) -> Option<ParsedJavaVersion> {
    let cleaned = raw.trim().trim_matches('"');
    if cleaned.is_empty() {
        return None;
    }

    let (before_plus, plus_part) = match cleaned.split_once('+') {
        Some((head, tail)) => (head, Some(tail)),
        None => (cleaned, None),
    };
    let mut build = plus_part.and_then(parse_leading_digits).unwrap_or(0);

    let (core_part, dash_part) = match before_plus.split_once('-') {
        Some((head, tail)) => (head, Some(tail)),
        None => (before_plus, None),
    };

    let mut core = Vec::new();
    for segment in core_part.split(['.', '_']) {
        if segment.is_empty() {
            break;
        }
        let Ok(value) = segment.parse::<u64>() else {
            break;
        };
        core.push(value);
    }
    if core.is_empty() {
        return None;
    }
    if core.first() == Some(&1) && core.len() > 1 {
        core.remove(0);
    }
    while core.len() > 1 && core.last() == Some(&0) {
        core.pop();
    }

    let prerelease = dash_part.and_then(|suffix| {
        if let Some(b_num) = parse_b_build_number(suffix) {
            if build == 0 {
                build = b_num;
            }
            return None;
        }
        let (pre_text, suffix_build) = split_trailing_build_tag(suffix);
        if build == 0
            && let Some(b_num) = suffix_build
        {
            build = b_num;
        }
        let trimmed = pre_text.trim();
        let lower = trimmed.to_ascii_lowercase();
        if trimmed.is_empty() || matches!(lower.as_str(), "ga" | "lts") {
            None
        } else {
            Some(tokenize_prerelease(&lower))
        }
    });

    Some(ParsedJavaVersion {
        core,
        prerelease,
        build,
    })
}

/// 提取字符串开头的连续 ASCII 数字并解析为 `u64`。
fn parse_leading_digits(text: &str) -> Option<u64> {
    let digits_len = text.bytes().take_while(u8::is_ascii_digit).count();
    if digits_len == 0 {
        return None;
    }
    text[..digits_len].parse::<u64>().ok()
}

/// 解析形如 `b06` 或 `B12` 的纯构建号标识。
fn parse_b_build_number(text: &str) -> Option<u64> {
    let rest = text.strip_prefix('b').or_else(|| text.strip_prefix('B'))?;
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    rest.parse::<u64>().ok()
}

/// 拆分预发布后缀末尾可能附带的 `-bN` 构建号。
fn split_trailing_build_tag(suffix: &str) -> (&str, Option<u64>) {
    if let Some((head, tail)) = suffix.rsplit_once('-')
        && let Some(build) = parse_b_build_number(tail)
    {
        return (head, Some(build));
    }
    (suffix, None)
}

/// 将小写预发布标签拆分为数值/文本词元序列，用于自然序比较。
fn tokenize_prerelease(lower: &str) -> Vec<VersionToken> {
    let mut tokens = Vec::new();
    let bytes = lower.as_bytes();
    let mut idx = 0;

    while idx < bytes.len() {
        let b = bytes[idx];
        if matches!(b, b'.' | b'-' | b'_') {
            idx += 1;
            continue;
        }
        if b.is_ascii_digit() {
            let start = idx;
            while idx < bytes.len() && bytes[idx].is_ascii_digit() {
                idx += 1;
            }
            if let Ok(num) = lower[start..idx].parse::<u64>() {
                tokens.push(VersionToken::Num(num));
            }
        } else {
            let start = idx;
            while idx < bytes.len()
                && !bytes[idx].is_ascii_digit()
                && !matches!(bytes[idx], b'.' | b'-' | b'_')
            {
                idx += 1;
            }
            tokens.push(VersionToken::Text(lower[start..idx].to_owned()));
        }
    }

    tokens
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
