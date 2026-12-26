//! 实例管理页异步动作：改名、覆写持久化、硬链接秒复制、安全删除与根目录切换。

use std::path::PathBuf;

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_content::store::{DuplicateInstanceRequest, ResourceManager};
use silex_core::config::{ConfigStore, InstanceIsolationOverride};
use silex_core::instance::{InstanceConfig, InstanceManager};

use crate::runtime::TokioRuntime;
use crate::state::{AppState, ToastKind};

/// 表单原始字段解析为合法的 [`InstanceConfig`]。
///
/// 空白字符串代表“未覆写（跟随全局或默认）”；非空数字字段须为正整数且满足 `min <= max`。
pub(crate) fn parse_instance_config_form(
    isolation: InstanceIsolationOverride,
    java_path: Option<PathBuf>,
    min_mem_raw: &str,
    max_mem_raw: &str,
    win_w_raw: &str,
    win_h_raw: &str,
    jvm_args_raw: &str,
) -> Result<InstanceConfig, String> {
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
    let versions = cx.global::<AppState>().instances.clone();
    versions.update(cx, |state, cx| {
        state.open_detail(instance_id.clone(), cx);
    });
    crate::state::instances::resources::actions::sync_and_load_instance(cx, instance_id.clone());
    crate::state::instances::worlds::refresh_instance_worlds(cx, instance_id);
}

/// 原子保存单实例覆写配置到 `instance.toml` 并刷新实例列表。
pub(crate) fn save_instance_config(cx: &mut App, instance_id: String, config: InstanceConfig) {
    let (layout, versions) = {
        let app = cx.global::<AppState>();
        (app.config.storage_layout(), app.instances.clone())
    };
    let layout_for_bg = layout.clone();

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || {
            InstanceManager::new(layout_for_bg).update_overrides(&instance_id, config)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(_))) => {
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
        (app.config.storage_layout(), app.instances.clone())
    };
    let layout_for_bg = layout.clone();

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || {
            InstanceManager::new(layout_for_bg).rename(&instance_id, &new_name)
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
        (app.config.storage_layout(), app.instances.clone())
    };
    let layout_for_bg = layout.clone();

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || {
            let mgr = ResourceManager::open(layout_for_bg)?;
            mgr.duplicate_instance(
                &source_id,
                DuplicateInstanceRequest::new(new_name).with_saves(include_saves),
            )
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(report))) => {
                let new_name = report.instance.manifest.name;
                let linked = report.linked_resources;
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
            _ => {}
        });
    })
    .detach();
}

/// 切换全局方案 A 数据根目录、持久化 `config.toml` 并重新扫描实例。
pub(crate) fn switch_minecraft_dir(cx: &mut App, new_dir: PathBuf) {
    let (config_snapshot, paths, layout) = {
        let app = cx.global_mut::<AppState>();
        app.config.minecraft_dir = new_dir;
        (
            app.config.clone(),
            app.paths.clone(),
            app.config.storage_layout(),
        )
    };
    let versions = cx.global::<AppState>().instances.clone();
    versions.update(cx, |s, cx| {
        s.close_detail(cx);
        s.refresh_instances(layout, cx);
    });
    crate::state::instances::resources::maintenance::refresh_library_stats(cx);

    if let Some(p) = paths {
        let config_file = p.config_file();
        let default_mc = p.default_minecraft_dir();
        if let Some(task) = TokioRuntime::spawn(cx, async move {
            tokio::task::spawn_blocking(move || {
                ConfigStore::new(config_file, default_mc).save(&config_snapshot)
            })
            .await
        }) {
            cx.spawn(async move |cx: &mut AsyncApp| {
                let _ = task.await;
                cx.update(|cx| {
                    AppState::push_toast(
                        cx,
                        ToastKind::Success,
                        t!("versions.dir_switched").to_string(),
                    );
                });
            })
            .detach();
        }
    }
}

/// 安全删除独立实例（先解除 Windows 只读硬链接、清理索引引用再删目录）。
pub(crate) fn delete_instance(cx: &mut App, instance_id: String) {
    let (layout, versions) = {
        let app = cx.global::<AppState>();
        (app.config.storage_layout(), app.instances.clone())
    };
    let layout_for_bg = layout.clone();
    let id_for_bg = instance_id.clone();

    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || {
            let mgr = ResourceManager::open(layout_for_bg)?;
            mgr.remove_instance(&id_for_bg)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(()))) => {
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
            _ => {}
        });
    })
    .detach();
}
