//! 本地 Minecraft 客户端 `.jar` 发现与语义版本排序。

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::sys::id::validate_safe_id;

/// 本地发现的单个版本客户端 `.jar` 候选条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct JarCandidate {
    /// 版本目录名（如 `"1.21.4"`）。
    pub(super) version_id: String,
    /// 客户端 `.jar` 文件绝对路径。
    pub(super) jar_path: PathBuf,
    /// `.jar` 文件字节长度，用于缓存指纹比对。
    pub(super) file_len: u64,
    /// `.jar` 文件最后修改时间（Unix 秒），用于同分排序与缓存指纹比对。
    pub(super) modified_unix_secs: u64,
    /// 解析后的主版本号数字序列（如 `[1, 21, 4]`）。
    version_numbers: Vec<u32>,
    /// 是否为正式版（不含 `-` 预发布/修饰后缀）。
    is_release: bool,
}

/// 扫描 `versions_dir` 下所有可用客户端 `.jar`，并按优先级排序。
///
/// 排序规则：
/// 1. 若指定了 `preferred_version`，对应的版本候选置顶；
/// 2. 其余候选按语义版本号降序（正式版优先于同号预发布版）；
/// 3. 版本号相同时按文件修改时间降序，再按版本名降序以保证确定性。
pub(super) fn discover_jar_candidates(
    versions_dir: &Path,
    preferred_version: Option<&str>,
) -> Vec<JarCandidate> {
    if !versions_dir.is_dir() {
        return Vec::new();
    }

    let Ok(entries) = fs::read_dir(versions_dir) else {
        return Vec::new();
    };

    let mut candidates = Vec::new();
    for entry in entries.flatten() {
        let version_dir = entry.path();
        if !version_dir.is_dir() {
            continue;
        }
        let Some(version_id) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Some(jar_path) = find_version_jar(&version_dir, &version_id) else {
            continue;
        };
        let Ok(meta) = fs::metadata(&jar_path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }

        let modified_unix_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        let (version_numbers, is_release) = parse_version_key(&version_id);

        candidates.push(JarCandidate {
            version_id,
            jar_path,
            file_len: meta.len(),
            modified_unix_secs,
            version_numbers,
            is_release,
        });
    }

    candidates.sort_by(|a, b| compare_candidates(a, b, preferred_version));
    candidates
}

/// 将任意 `version_id` 转换为跨平台安全的单段缓存目录名。
pub(super) fn sanitize_version_dir_name(version_id: &str) -> String {
    if validate_safe_id("version_id", version_id).is_ok() {
        return version_id.to_owned();
    }

    let mut sanitized = String::with_capacity(version_id.len());
    for ch in version_id.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
            sanitized.push(ch);
        } else {
            sanitized.push('_');
        }
    }
    let trimmed = sanitized.trim_matches(|c| c == '.' || c == ' ');
    if trimmed.is_empty() || validate_safe_id("version_id", trimmed).is_err() {
        format!("ver_{}", stable_hash_hex(version_id))
    } else {
        trimmed.to_owned()
    }
}

/// 在版本目录中定位客户端 `.jar`（优先 `<version_id>.jar`，其次大小写不敏感同名 `.jar`）。
fn find_version_jar(version_dir: &Path, version_id: &str) -> Option<PathBuf> {
    let expected_name = format!("{version_id}.jar");
    let direct = version_dir.join(&expected_name);
    if direct.is_file() {
        return Some(direct);
    }

    let entries = fs::read_dir(version_dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.eq_ignore_ascii_case(&expected_name) {
            return Some(path);
        }
    }
    None
}

/// 解析版本标识中的语义数字段与正式版标志。
///
/// 示例：
/// - `"1.21.9"` -> `([1, 21, 9], true)`
/// - `"1.21.4-rc1"` -> `([1, 21, 4], false)`
/// - `"24w14a"` -> `([24, 14], false)`
fn parse_version_key(version_id: &str) -> (Vec<u32>, bool) {
    let (head, has_suffix) = match version_id.split_once(['-', '+']) {
        Some((prefix, _)) => (prefix, true),
        None => (version_id, false),
    };

    let head_nums = extract_u32_segments(head);
    if !head_nums.is_empty() {
        let is_pure_dotted_release =
            !has_suffix && head.chars().all(|ch| ch.is_ascii_digit() || ch == '.');
        return (head_nums, is_pure_dotted_release);
    }

    (extract_u32_segments(version_id), false)
}

/// 提取字符串中所有连续十进制数字段。
fn extract_u32_segments(raw: &str) -> Vec<u32> {
    let mut nums = Vec::new();
    let mut current: Option<u32> = None;

    for ch in raw.chars() {
        if let Some(digit) = ch.to_digit(10) {
            current = Some(
                current
                    .unwrap_or(0)
                    .saturating_mul(10)
                    .saturating_add(digit),
            );
        } else if let Some(val) = current.take() {
            nums.push(val);
        }
    }
    if let Some(val) = current {
        nums.push(val);
    }
    nums
}

/// 按首选版本、语义版本号降序、正式版优先、修改时间降序比较两个候选 `.jar`。
fn compare_candidates(
    a: &JarCandidate,
    b: &JarCandidate,
    preferred_version: Option<&str>,
) -> Ordering {
    if let Some(pref) = preferred_version {
        let a_pref = a.version_id == pref;
        let b_pref = b.version_id == pref;
        if a_pref != b_pref {
            return if a_pref {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
    }

    compare_version_numbers(&b.version_numbers, &a.version_numbers)
        .then_with(|| b.is_release.cmp(&a.is_release))
        .then_with(|| b.modified_unix_secs.cmp(&a.modified_unix_secs))
        .then_with(|| b.version_id.cmp(&a.version_id))
}

/// 逐段比较两个版本号数字序列（缺失段按 0 补齐，使 `[1, 21, 1] > [1, 21]`）。
fn compare_version_numbers(a: &[u32], b: &[u32]) -> Ordering {
    let max_len = a.len().max(b.len());
    for idx in 0..max_len {
        let lhs = a.get(idx).copied().unwrap_or(0);
        let rhs = b.get(idx).copied().unwrap_or(0);
        let ord = lhs.cmp(&rhs);
        if ord != Ordering::Equal {
            return ord;
        }
    }
    Ordering::Equal
}

/// 计算简短稳定哈希（FNV-1a 64 位十六进制），用于极少数非安全版本名兜底。
fn stable_hash_hex(input: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in input.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}
