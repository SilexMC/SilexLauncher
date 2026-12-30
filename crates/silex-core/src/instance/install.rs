//! 原版安装完成后自动初始化方案 A 独立实例的组合编排。
//!
//! 通过在 `instance` 域为 [`VanillaInstaller`] 提供固有方法 [`VanillaInstaller::install_version`]，
//! 彻底解除 `minecraft -> instance` 的反向依赖，同时对既有调用方保持零破坏兼容。

use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, Result};
use crate::instance::{CreateInstanceRequest, InstanceManager, InstanceRecord};
use crate::minecraft::{
    InstallEvent, InstallOptions, InstallProgressCallback, InstallReport, VanillaInstaller,
};

impl VanillaInstaller {
    /// 下载并安装指定版本 ID 的全部原版文件；当启用 `options.auto_init_instance` 且提供
    /// `storage_layout` 时，在安装完成后自动在 `instances/<id>/` 创建独立实例记录。
    pub async fn install_version(
        &self,
        version_id: &str,
        options: &InstallOptions,
        cancel: CancellationToken,
        progress: Option<InstallProgressCallback>,
    ) -> Result<InstallReport<InstanceRecord>> {
        let shared_report = self
            .install_shared_core(
                version_id,
                options,
                cancel,
                progress.as_ref().map(Arc::clone),
                false,
            )
            .await?;
        let instance = if options.auto_init_instance
            && let Some(layout) = &options.storage_layout
        {
            let layout_owned = layout.clone();
            let inst_name = options.instance_name.as_deref().unwrap_or(version_id);
            let mut req = CreateInstanceRequest::new(inst_name, version_id);
            if let Some(custom_id) = options.instance_id.as_deref() {
                req = req.with_custom_id(custom_id);
            }
            let fallback_path = layout.instances_dir();
            let record =
                tokio::task::spawn_blocking(move || InstanceManager::new(layout_owned).create(req))
                    .await
                    .map_err(|err| CoreError::Io {
                        path: fallback_path,
                        source: std::io::Error::other(format!("blocking task join error: {err}")),
                    })??;
            Some(record)
        } else {
            None
        };

        let report = shared_report.with_instance(instance);
        if let Some(cb) = progress.as_ref() {
            cb(InstallEvent::Completed {
                total_files: report.total_files,
                downloaded_files: report.downloaded_files,
                skipped_files: report.skipped_files,
            });
        }
        Ok(report)
    }
}
