//! Mod Loader 安装器域（Fabric / NeoForge / Forge / OptiFine）。

mod exec;
pub mod fabric;
pub mod forge;
pub mod neoforge;
pub mod optifine;
pub mod processor;
pub mod service;

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::{CoreError, Result};
use crate::net::{MirrorProvider, ResourceKind};
use crate::platform::config::StorageLayout;

pub use fabric::{
    FABRIC_META_BASE_URL, FabricInstallEvent, FabricInstallOptions, FabricInstallReport,
    FabricInstaller, FabricIntermediaryVersion, FabricLoaderEntry, FabricLoaderVersion,
    FabricProgressCallback,
};
pub use forge::{
    FORGE_MAVEN_BASE_URL, FORGE_METADATA_URL, ForgeInstallEvent, ForgeInstallMode,
    ForgeInstallOptions, ForgeInstallReport, ForgeInstaller, ForgeProgressCallback,
    ForgeVersionEntry, build_forge_installer_url, parse_forge_version_list,
};
pub use neoforge::{
    NEOFORGE_API_BASE_URL, NEOFORGE_MAVEN_BASE_URL, NeoForgeInstallEvent, NeoForgeInstallOptions,
    NeoForgeInstallReport, NeoForgeInstaller, NeoForgeProgressCallback, NeoForgeVersionEntry,
    filter_neoforge_versions, neoforge_version_prefix,
};
pub use optifine::{
    LAUNCHWRAPPER_LEGACY_COORD, LAUNCHWRAPPER_LEGACY_VERSION, OPTIFINE_BMCLAPI_BASE_URL,
    OptiFineInstallEvent, OptiFineInstallMode, OptiFineInstallOptions, OptiFineInstallReport,
    OptiFineInstaller, OptiFineProgressCallback, OptiFineVersionEntry, parse_optifine_version_list,
    split_optifine_version,
};
pub use processor::{
    InstallProfile, ProcessorEvent, ProcessorExecutionReport, ProcessorProgressCallback,
    ProcessorRunOptions, ProcessorRunner, ProcessorSpec, ProfileDataValue,
};
pub use service::{
    LoaderInstallOutcome, LoaderInstallRequest, LoaderService, LoaderVersionSummary,
};

/// 将安装完成的 Mod Loader 绑定到目标方案 A 独立实例的规格。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceBinding {
    /// 方案 A 存储根布局（`<silex_root>`）。
    pub layout: StorageLayout,
    /// 目标独立实例稳定 ID。
    pub instance_id: String,
}

impl InstanceBinding {
    /// 基于存储布局与实例 ID 构造绑定描述。
    pub fn new(layout: StorageLayout, instance_id: impl Into<String>) -> Self {
        Self {
            layout,
            instance_id: instance_id.into(),
        }
    }
}

/// 远程元数据文本拉取大小上限（16 MiB），防止异常超大响应体耗尽内存。
const MAX_METADATA_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;

/// 校验版本号或版本 ID 为单一安全路径片段。
///
/// 拒绝空值、首尾空白、内部空白、控制字符、路径穿越、分隔符、URL 保留字符及 Windows 非法文件名字符。
pub(crate) fn validate_safe_id(label: &str, value: &str) -> Result<()> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed != value
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains("..")
        || value.chars().any(|ch| {
            ch.is_control()
                || ch.is_whitespace()
                || matches!(
                    ch,
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '#' | '&' | '%'
                )
        })
    {
        return Err(CoreError::InvalidMetadata {
            detail: format!("unsafe {label} '{value}'"),
        });
    }
    Ok(())
}

/// 经 [`MirrorProvider`] 按候选优先级请求文本资源，支持自动回退与取消。
pub(crate) async fn fetch_text_with_mirror(
    client: &reqwest::Client,
    mirror: &dyn MirrorProvider,
    kind: ResourceKind,
    official_url: &str,
    cancel: &CancellationToken,
) -> Result<String> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }

    let candidates = mirror.resolve_candidates(kind, official_url)?;
    if candidates.is_empty() {
        return Err(CoreError::Mirror {
            url: official_url.to_owned(),
            detail: "mirror provider returned no candidate urls".to_owned(),
        });
    }

    let mut last_url = official_url.to_owned();
    let mut last_detail = String::new();

    for candidate in candidates {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        last_url = candidate.clone();
        let mut resp = tokio::select! {
            () = cancel.cancelled() => return Err(CoreError::Cancelled),
            res = client.get(&candidate).send() => match res {
                Ok(resp) => resp,
                Err(err) => {
                    last_detail = format!("request error: {err}");
                    continue;
                }
            }
        };

        let status = resp.status();
        if !status.is_success() {
            last_detail = format!("unexpected http status {status}");
            continue;
        }

        if let Some(len) = resp.content_length()
            && len > MAX_METADATA_RESPONSE_BYTES
        {
            last_detail = format!("response body exceeds limit ({len} bytes)");
            continue;
        }

        let mut raw_bytes = Vec::new();
        let mut read_failed = false;
        loop {
            let chunk_res = tokio::select! {
                () = cancel.cancelled() => return Err(CoreError::Cancelled),
                res = resp.chunk() => res,
            };
            match chunk_res {
                Ok(Some(chunk)) => {
                    if (raw_bytes.len() as u64).saturating_add(chunk.len() as u64)
                        > MAX_METADATA_RESPONSE_BYTES
                    {
                        last_detail = "response body exceeded max size limit".to_owned();
                        read_failed = true;
                        break;
                    }
                    raw_bytes.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(err) => {
                    last_detail = format!("failed to read response body: {err}");
                    read_failed = true;
                    break;
                }
            }
        }
        if read_failed {
            continue;
        }

        let body = match String::from_utf8(raw_bytes) {
            Ok(text) => text,
            Err(err) => {
                last_detail = format!("response body is not valid utf-8: {err}");
                continue;
            }
        };

        return Ok(body);
    }

    Err(CoreError::Mirror {
        url: last_url,
        detail: last_detail,
    })
}

/// 以“临时文件 + `sync_all` + 原子重命名”方式安全写入 UTF-8 文本文件。
pub(crate) fn write_text_atomic(path: &Path, content: &str) -> Result<()> {
    let parent = path.parent().ok_or_else(|| CoreError::InvalidConfig {
        detail: format!("target path has no parent directory: {}", path.display()),
    })?;
    fs::create_dir_all(parent).map_err(|source| io_err(parent, source))?;

    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_owned());
    let tmp_path = parent.join(format!(".{file_name}.{}.tmp", Uuid::new_v4()));

    let write_res = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(source) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(io_err(&tmp_path, source));
    }

    if let Err(source) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(io_err(path, source));
    }

    Ok(())
}

/// 构造路径关联的标准 I/O 错误。
pub(crate) fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}
