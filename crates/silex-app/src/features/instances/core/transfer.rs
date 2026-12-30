//! 实例图标持久化、外部目录导入与 `.mrpack` 导出异步动作。

use std::fs;
use std::path::PathBuf;

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_content::modpack::{MrpackExportOptions, export_mrpack};
use silex_content::modrinth::ModrinthClient;
use silex_content::store::{ImportExternalRequest, ResourceManager};
use silex_core::instance::InstanceManager;
use tokio_util::sync::CancellationToken;

use crate::app::{AppState, ToastKind};
use crate::features::instances::core::helpers::{
    SUPPORTED_ICON_EXTENSIONS, validate_custom_icon_path,
};
use crate::features::instances::resources::maintenance as res_maintenance;
use crate::infra::runtime::TokioRuntime;
use crate::ui::format::format_file_size;

/// 自定义实例图标文件体积上限（4 MiB）。
const MAX_CUSTOM_ICON_BYTES: u64 = 4 * 1024 * 1024;

/// 复制并持久化用户选择的自定义实例图标（保存为实例目录下 `icon.<ext>`）。
pub(crate) fn set_instance_icon(cx: &mut App, instance_id: String, source_file: PathBuf) {
    let ext = match validate_custom_icon_path(&source_file) {
        Ok(ext) => ext,
        Err(key) => {
            AppState::push_toast(cx, ToastKind::Warning, t!(key).to_string());
            return;
        }
    };

    let (layout, versions) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            crate::features::instances::InstanceStoreGlobal::entity(cx),
        )
    };

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            let meta = fs::metadata(&source_file).map_err(|err| err.to_string())?;
            if meta.len() > MAX_CUSTOM_ICON_BYTES {
                return Err(t!("versions.icon_too_large").to_string());
            }
            let mgr = InstanceManager::new(layout);
            let record = mgr.get(&instance_id).map_err(|err| err.to_string())?;
            for old_ext in SUPPORTED_ICON_EXTENSIONS {
                let candidate = record.instance_dir.join(format!("icon.{old_ext}"));
                if candidate.is_file() {
                    let _ = fs::remove_file(&candidate);
                }
            }
            let file_name = format!("icon.{ext}");
            let target = record.instance_dir.join(&file_name);
            fs::copy(&source_file, &target).map_err(|err| err.to_string())?;
            mgr.update_icon(&instance_id, Some(PathBuf::from(file_name)))
                .map_err(|err| err.to_string())?;
            Ok(())
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(()))) => {
                let layout = cx.global::<AppState>().config.storage_layout();
                versions.update(cx, |s, cx| s.refresh_instances(layout, cx));
                AppState::push_toast(
                    cx,
                    ToastKind::Success,
                    t!("versions.icon_updated_toast").to_string(),
                );
            }
            Ok(Ok(Err(msg))) => {
                AppState::push_toast(cx, ToastKind::Error, msg);
            }
            _ => {}
        });
    })
    .detach();
}

/// 切换实例图标为自带的默认 SVG 方块图标（以 `builtin:<id>` 保存）。
pub(crate) fn set_instance_builtin_icon(
    cx: &mut App,
    instance_id: String,
    kind: crate::ui::widgets::PixelBlockKind,
) {
    let (layout, versions) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            crate::features::instances::InstanceStoreGlobal::entity(cx),
        )
    };
    let builtin_path = PathBuf::from(format!("builtin:{}", kind.id()));

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_core::Result<()> {
            let mgr = InstanceManager::new(layout);
            let record = mgr.update_icon(&instance_id, Some(builtin_path))?;
            for old_ext in SUPPORTED_ICON_EXTENSIONS {
                let candidate = record.instance_dir.join(format!("icon.{old_ext}"));
                if candidate.is_file() {
                    let _ = fs::remove_file(&candidate);
                }
            }
            Ok(())
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(()))) => {
                let layout = cx.global::<AppState>().config.storage_layout();
                versions.update(cx, |s, cx| s.refresh_instances(layout, cx));
            }
            Ok(Ok(Err(err))) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            _ => {}
        });
    })
    .detach();
}

/// 清除实例自定义图标并恢复默认像素方块图标。
pub(crate) fn clear_instance_icon(cx: &mut App, instance_id: String) {
    let (layout, versions) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            crate::features::instances::InstanceStoreGlobal::entity(cx),
        )
    };

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_core::Result<()> {
            let mgr = InstanceManager::new(layout);
            let record = mgr.update_icon(&instance_id, None)?;
            for old_ext in SUPPORTED_ICON_EXTENSIONS {
                let candidate = record.instance_dir.join(format!("icon.{old_ext}"));
                if candidate.is_file() {
                    let _ = fs::remove_file(&candidate);
                }
            }
            Ok(())
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(()))) => {
                let layout = cx.global::<AppState>().config.storage_layout();
                versions.update(cx, |s, cx| s.refresh_instances(layout, cx));
                AppState::push_toast(
                    cx,
                    ToastKind::Info,
                    t!("versions.icon_reset_toast").to_string(),
                );
            }
            Ok(Ok(Err(err))) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            _ => {}
        });
    })
    .detach();
}

/// 导入外部 `.minecraft` / PCL / HMCL 目录为方案 A 独立实例。
pub(crate) fn import_external_instance(cx: &mut App, req: ImportExternalRequest) {
    let (layout, versions) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            crate::features::instances::InstanceStoreGlobal::entity(cx),
        )
    };
    if versions.read(cx).importing_external {
        return;
    }
    versions.update(cx, |s, cx| {
        s.importing_external = true;
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || -> silex_content::Result<_> {
            let mgr = ResourceManager::open(layout)?;
            mgr.import_external_instance(req)
        })
        .await
    }) else {
        versions.update(cx, |s, cx| {
            s.importing_external = false;
            cx.notify();
        });
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            versions.update(cx, |s, cx| {
                s.importing_external = false;
                cx.notify();
            });
            match outcome {
                Ok(Ok(Ok(report))) => {
                    let layout = cx.global::<AppState>().config.storage_layout();
                    versions.update(cx, |s, cx| s.refresh_instances(layout, cx));
                    res_maintenance::refresh_library_stats(cx);
                    AppState::push_toast(
                        cx,
                        ToastKind::Success,
                        t!(
                            "versions.import_external_done_toast",
                            name = report.instance.manifest.name,
                            resources = report.ingested_new + report.deduplicated,
                            files = report.copied_exclusive_files
                        )
                        .to_string(),
                    );
                }
                Ok(Ok(Err(err))) => {
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                }
                Err(err) => {
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                }
                _ => {}
            }
        });
    })
    .detach();
}

/// 将指定独立实例导出为标准 `.mrpack` 整合包（可选联网 Modrinth SHA-512 瘦身）。
pub(crate) fn export_instance_mrpack(
    cx: &mut App,
    instance_id: String,
    output_path: PathBuf,
    options: MrpackExportOptions,
) {
    let (http_client, layout, versions) = {
        let app = cx.global::<AppState>();
        (
            app.http_client(),
            app.config.storage_layout(),
            crate::features::instances::InstanceStoreGlobal::entity(cx),
        )
    };
    if versions.read(cx).exporting {
        return;
    }
    versions.update(cx, |s, cx| {
        s.exporting = true;
        s.last_export_report = None;
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let modrinth_client = ModrinthClient::new(http_client);
        let mgr = ResourceManager::open(layout)?;
        export_mrpack(
            &instance_id,
            &output_path,
            &mgr,
            Some(&modrinth_client),
            &options,
            CancellationToken::new(),
        )
        .await
    }) else {
        versions.update(cx, |s, cx| {
            s.exporting = false;
            cx.notify();
        });
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            let mut toast = None;
            versions.update(cx, |s, cx| {
                s.exporting = false;
                match outcome {
                    Ok(Ok(report)) => {
                        let file_name = report
                            .output_path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| report.output_path.display().to_string());
                        let size = format_file_size(report.archive_size_bytes);
                        let msg = t!(
                            "versions.export_done_toast",
                            file = file_name,
                            remote = report.remote_file_count,
                            overrides = report.override_file_count,
                            size = size
                        )
                        .to_string();
                        s.last_export_report = Some(report);
                        toast = Some((ToastKind::Success, msg));
                    }
                    Ok(Err(err)) => {
                        toast = Some((ToastKind::Error, err.to_string()));
                    }
                    Err(err) => {
                        toast = Some((ToastKind::Error, err.to_string()));
                    }
                }
                cx.notify();
            });
            if let Some((kind, msg)) = toast {
                AppState::push_toast(cx, kind, msg);
            }
        });
    })
    .detach();
}
