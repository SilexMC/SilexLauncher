//! 方案 A 独立实例 ID slug 生成与原子目录分配辅助。

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use uuid::Uuid;

use crate::error::{CoreError, Result};
use crate::platform::config::{StorageLayout, validate_safe_id};

/// 原子创建无碰撞、跨平台安全的稳定实例目录并返回 `(id, path)`。
pub(super) fn allocate_and_create_dir(
    layout: &StorageLayout,
    name: &str,
    mc_version: &str,
) -> Result<(String, PathBuf)> {
    let prefix = safe_id_prefix(name, mc_version);
    if let Some(created) = try_create_candidate(layout, &prefix)? {
        return Ok(created);
    }
    for suffix in 2..=9999u32 {
        let candidate = format!("{prefix}-{suffix}");
        if let Some(created) = try_create_candidate(layout, &candidate)? {
            return Ok(created);
        }
    }
    for _ in 0..16 {
        let short_uuid = Uuid::new_v4().simple().to_string();
        let candidate = format!("{prefix}-{}", &short_uuid[..8]);
        if let Some(created) = try_create_candidate(layout, &candidate)? {
            return Ok(created);
        }
    }
    Err(CoreError::InvalidConfig {
        detail: format!("failed to allocate unique instance id for prefix: {prefix}"),
    })
}

fn try_create_candidate(layout: &StorageLayout, id: &str) -> Result<Option<(String, PathBuf)>> {
    let dir = layout.instance_dir(id);
    match fs::create_dir(&dir) {
        Ok(()) => Ok(Some((id.to_owned(), dir))),
        Err(err) if err.kind() == ErrorKind::AlreadyExists => Ok(None),
        Err(source) => Err(io_err(&dir, source)),
    }
}

/// 生成通过 `validate_safe_id` 校验的基础 slug 前缀（规避 Windows 保留设备名等）。
fn safe_id_prefix(name: &str, mc_version: &str) -> String {
    let base = slugify(name);
    let raw = if base.is_empty() {
        let ver_slug = slugify(mc_version);
        if ver_slug.is_empty() {
            "instance".to_owned()
        } else {
            format!("mc-{ver_slug}")
        }
    } else {
        base
    };
    if validate_safe_id("instance_id", &raw).is_ok() {
        raw
    } else {
        format!("inst-{raw}")
    }
}

/// 将任意显示名转换为跨平台安全的小写 ASCII slug。
fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if (ch == '-' || ch == '_' || ch == '.' || ch.is_whitespace())
            && !out.is_empty()
            && !prev_dash
        {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 48 {
            break;
        }
    }
    out.trim_matches('-').to_owned()
}

fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}
