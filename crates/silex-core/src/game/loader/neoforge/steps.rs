//! NeoForge 安装器阶段辅助函数（前置校验、元数据落盘与实例绑定）。

use std::path::PathBuf;

use crate::error::{CoreError, Result};
use crate::game::loader::common::{
    bind_instance_loader, ensure_parent_minecraft_jar, prepare_version_metadata,
    write_version_metadata_atomic,
};
use crate::game::loader::neoforge::types::BROKEN_LEGACY_VERSION;
use crate::game::loader::neoforge::{
    NeoForgeInstallEvent, NeoForgeInstallOptions, NeoForgeProgressCallback, emit_event,
};
use crate::game::loader::validate_safe_id;
use crate::game::minecraft::VersionMetadata;
use crate::instance::{InstanceRecord, LoaderKind};

/// 校验 NeoForge 安装输入参数、屏蔽已知损坏版本并异步确认父原版 JAR 存在。
pub(super) async fn validate_and_locate_parent_jar(
    mc_version: &str,
    neoforge_version: &str,
    options: &NeoForgeInstallOptions,
) -> Result<PathBuf> {
    validate_safe_id("minecraft version", mc_version)?;
    validate_safe_id("neoforge version", neoforge_version)?;
    if mc_version == "1.20.1"
        && neoforge_version
            .strip_prefix("1.20.1-")
            .unwrap_or(neoforge_version)
            == BROKEN_LEGACY_VERSION
    {
        return Err(CoreError::InvalidConfig {
            detail: format!(
                "neoforge legacy version '{BROKEN_LEGACY_VERSION}' is known broken and unavailable"
            ),
        });
    }
    if let Some(custom_id) = &options.custom_version_id {
        validate_safe_id("custom neoforge version id", custom_id)?;
    }

    ensure_parent_minecraft_jar(&options.shared_dir, mc_version).await
}

/// 异步原子写入 NeoForge 版本元数据 JSON 并可选绑定至目标独立实例。
pub(super) async fn finalize_neoforge_metadata(
    mut version_meta: VersionMetadata,
    mc_version: &str,
    neoforge_version: &str,
    options: &NeoForgeInstallOptions,
    progress: Option<&NeoForgeProgressCallback>,
) -> Result<(String, PathBuf, Option<InstanceRecord>)> {
    let version_id = prepare_version_metadata(
        &mut version_meta,
        mc_version,
        options.custom_version_id.as_deref(),
        "neoforge",
    )?;
    emit_event(
        progress,
        NeoForgeInstallEvent::WritingVersionMetadata {
            version_id: version_id.clone(),
        },
    );
    let version_json_path =
        write_version_metadata_atomic(&options.shared_dir, &version_id, &version_meta, "neoforge")
            .await?;
    let instance = bind_instance_loader(
        options.bind_instance.as_ref(),
        LoaderKind::NeoForge,
        neoforge_version,
        &version_id,
    )
    .await?;

    Ok((version_id, version_json_path, instance))
}
