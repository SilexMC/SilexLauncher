//! 跨平台安全单段标识符校验原语。

use std::path::{Component, Path};

use crate::error::{CoreError, Result};

/// Windows 保留设备名列表（不区分大小写，含带扩展名形式）。
const WINDOWS_RESERVED_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// 校验字符串为跨平台安全的单一路径段标识符。
///
/// 拒绝以下情况并返回 [`CoreError::InvalidConfig`]：
/// - 空串或包含首尾空白；
/// - `.`、`..`、包含 `..` 子串或以 `.` 结尾；
/// - 控制字符（含 `\0`）、路径分隔符（`/`、`\`）及 Windows 非法文件名字符（`:*?"<>|`）；
/// - Windows 保留设备名（`CON`、`PRN`、`AUX`、`NUL`、`COM1`-`COM9`、`LPT1`-`LPT9`，
///   大小写不敏感且包含带扩展名或词干带尾随空白的形式）；
/// - 经 [`Path::components`] 复核后不是单个 [`Component::Normal`] 分量。
pub fn validate_safe_id(label: &str, value: &str) -> Result<()> {
    let invalid = |reason: &str| {
        Err(CoreError::InvalidConfig {
            detail: format!("unsafe {label} '{value}': {reason}"),
        })
    };

    if value.is_empty() {
        return invalid("must not be empty");
    }
    if value.trim() != value {
        return invalid("must not have leading or trailing whitespace");
    }
    if value == "." || value == ".." || value.contains("..") {
        return invalid("must not contain path traversal segments");
    }
    if value.ends_with('.') {
        return invalid("must not end with a trailing dot");
    }
    if value.chars().any(is_forbidden_char) {
        return invalid("contains forbidden path or control characters");
    }
    if is_windows_reserved_name(value) {
        return invalid("matches a reserved Windows device name");
    }

    let mut components = Path::new(value).components();
    if !matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    ) {
        return invalid("must be a single normal path segment");
    }

    Ok(())
}

/// 判断字符是否属于控制字符、路径分隔符或 Windows 非法文件名字符。
fn is_forbidden_char(ch: char) -> bool {
    ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
}

/// 判断标识符词干（首个 `.` 之前并去除尾随空白）是否命中 Windows 保留设备名。
fn is_windows_reserved_name(value: &str) -> bool {
    let stem = value.split('.').next().unwrap_or(value).trim_end();
    WINDOWS_RESERVED_NAMES
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
}
