//! 实例管理页异步动作：改名、覆写持久化、硬链接秒复制与安全删除。

use std::path::PathBuf;

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_content::store::{DuplicateInstanceRequest, ResourceManager};
use silex_core::config::InstanceIsolationOverride;
use silex_core::instance::{InstanceConfig, InstanceManager};

use crate::app::{AppState, ToastKind};
use crate::infra::runtime::TokioRuntime;

/// 单实例配置表单原始输入字段。
pub struct InstanceConfigFormInput<'a> {
    /// 版本隔离覆写策略。
    pub isolation: InstanceIsolationOverride,
    /// 自定义 Java 可执行文件路径。
    pub java_path: Option<PathBuf>,
    /// 最小内存（MB）原始文本。
    pub min_mem_raw: &'a str,
    /// 最大内存（MB）原始文本。
    pub max_mem_raw: &'a str,
    /// 窗口宽度原始文本。
    pub win_w_raw: &'a str,
    /// 窗口高度原始文本。
    pub win_h_raw: &'a str,
    /// 自定义 JVM 参数原始文本。
    pub jvm_args_raw: &'a str,
}

/// 表单原始字段解析为合法的 [`InstanceConfig`]。
///
/// 空白字符串代表“未覆写（跟随全局或默认）”；非空数字字段须为正整数且满足 `min <= max`。
pub fn parse_instance_config_form(
    input: InstanceConfigFormInput<'_>,
) -> Result<InstanceConfig, String> {
    let InstanceConfigFormInput {
        isolation,
        java_path,
        min_mem_raw,
        max_mem_raw,
        win_w_raw,
        win_h_raw,
        jvm_args_raw,
    } = input;
    let parse_opt_u32 = |raw: &str| -> Result<Option<u32>, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let val = trimmed
            .parse::<u32>()
            .map_err(|_| t!("versions.invalid_number").to_string())?;
        if val == 0 {
            return Err(t!("versions.invalid_number").to_string());
        }
        Ok(Some(val))
    };

    let min_memory_mb = parse_opt_u32(min_mem_raw)?;
    let max_memory_mb = parse_opt_u32(max_mem_raw)?;
    let window_width = parse_opt_u32(win_w_raw)?;
    let window_height = parse_opt_u32(win_h_raw)?;
    let custom_jvm_args = jvm_args_raw.split_whitespace().map(str::to_owned).collect();

    let cfg = InstanceConfig {
        isolation,
        java_path: java_path.filter(|p| !p.as_os_str().is_empty()),
        min_memory_mb,
        max_memory_mb,
        window_width,
        window_height,
        custom_jvm_args,
    };
    cfg.validate().map_err(|err| err.to_string())?;
    Ok(cfg)
}

/// 打开实例详情并异步同步纳管资源与扫描世界存档。
pub(crate) fn open_instance_detail(cx: &mut App, instance_id: String) {
    let versions = crate::features::instances::InstanceStoreGlobal::entity(cx);
    versions.update(cx, |state, cx| {
        state.open_detail(instance_id.clone(), cx);
    });
    crate::features::instances::resources::actions::sync_and_load_instance(cx, instance_id.clone());
    crate::features::instances::core::worlds::refresh_instance_worlds(cx, instance_id);
}

/// 原子保存单实例覆写配置到 `instance.toml` 并刷新实例列表。
pub(crate) fn save_instance_config(cx: &mut App, instance_id: String, config: InstanceConfig) {
    let (layout, versions) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            crate::features::instances::InstanceStoreGlobal::entity(cx),
        )
    };

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || {
            InstanceManager::new(layout).update_overrides(&instance_id, config)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(_))) => {
                let layout = cx.global::<AppState>().config.storage_layout();
                versions.update(cx, |s, cx| s.refresh_instances(layout, cx));
                AppState::push_toast(
                    cx,
                    ToastKind::Success,
                    t!("versions.settings_saved").to_string(),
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

/// 修改独立实例的显示名称（不改动稳定目录名与 `id`）并刷新列表。
pub(crate) fn rename_instance(cx: &mut App, instance_id: String, new_name: String) {
    let (layout, versions) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            crate::features::instances::InstanceStoreGlobal::entity(cx),
        )
    };

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || {
            InstanceManager::new(layout).rename(&instance_id, &new_name)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(record))) => {
                let name = record.manifest.name;
                let layout = cx.global::<AppState>().config.storage_layout();
                versions.update(cx, |s, cx| s.refresh_instances(layout, cx));
                AppState::push_toast(
                    cx,
                    ToastKind::Success,
                    t!("versions.renamed_toast", name = name).to_string(),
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

/// 基于全局 CAS 硬链接快速复制一个独立实例。
pub(crate) fn duplicate_instance(
    cx: &mut App,
    source_id: String,
    new_name: String,
    include_saves: bool,
) {
    let (layout, versions) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            crate::features::instances::InstanceStoreGlobal::entity(cx),
        )
    };
    if versions.read(cx).is_mutating_instance() {
        return;
    }
    versions.update(cx, |s, cx| {
        s.duplicating_instance_id = Some(source_id.clone());
        s.confirm_delete_id = None;
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || {
            let mgr = ResourceManager::open(layout)?;
            mgr.duplicate_instance(
                &source_id,
                DuplicateInstanceRequest::new(new_name).with_saves(include_saves),
            )
        })
        .await
    }) else {
        versions.update(cx, |s, cx| {
            s.duplicating_instance_id = None;
            cx.notify();
        });
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            versions.update(cx, |s, cx| {
                s.duplicating_instance_id = None;
                cx.notify();
            });
            match outcome {
                Ok(Ok(Ok(report))) => {
                    let new_name = report.instance.manifest.name;
                    let linked = report.linked_resources;
                    let layout = cx.global::<AppState>().config.storage_layout();
                    versions.update(cx, |s, cx| s.refresh_instances(layout, cx));
                    AppState::push_toast(
                        cx,
                        ToastKind::Success,
                        t!(
                            "versions.duplicated_toast",
                            name = new_name,
                            linked = linked
                        )
                        .to_string(),
                    );
                }
                Ok(Ok(Err(err))) => {
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                }
                Ok(Err(err)) => {
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                }
                Err(err) => {
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                }
            }
        });
    })
    .detach();
}

/// 安全删除独立实例（先解除 Windows 只读硬链接、清理索引引用再删目录）。
pub(crate) fn delete_instance(cx: &mut App, instance_id: String) {
    let (layout, versions) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            crate::features::instances::InstanceStoreGlobal::entity(cx),
        )
    };
    if versions.read(cx).is_mutating_instance() {
        return;
    }
    versions.update(cx, |s, cx| {
        s.deleting_instance_id = Some(instance_id.clone());
        s.confirm_delete_id = None;
        cx.notify();
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || {
            let mgr = ResourceManager::open(layout)?;
            mgr.remove_instance(&instance_id)?;
            Ok::<String, silex_content::ContentError>(instance_id)
        })
        .await
    }) else {
        versions.update(cx, |s, cx| {
            s.deleting_instance_id = None;
            cx.notify();
        });
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            versions.update(cx, |s, cx| {
                s.deleting_instance_id = None;
                cx.notify();
            });
            match outcome {
                Ok(Ok(Ok(instance_id))) => {
                    let layout = cx.global::<AppState>().config.storage_layout();
                    versions.update(cx, |s, cx| {
                        s.close_detail(cx);
                        s.refresh_instances(layout, cx);
                    });
                    AppState::push_toast(
                        cx,
                        ToastKind::Warning,
                        format!("{}: {instance_id}", t!("versions.deleted_toast")),
                    );
                }
                Ok(Ok(Err(err))) => {
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                }
                Ok(Err(err)) => {
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                }
                Err(err) => {
                    AppState::push_toast(cx, ToastKind::Error, err.to_string());
                }
            }
        });
    })
    .detach();
}
