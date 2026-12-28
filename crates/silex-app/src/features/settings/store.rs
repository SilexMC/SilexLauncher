//! 全局设置页持久化动作、输入校验与外部 Java 运行时验证。

use std::path::PathBuf;

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_core::config::{
    AppConfig, CommunityFileNameFormat, ConfigStore, MirrorPolicy, ModListStyle, ProxyConfig,
    SourceMirrorMode,
};
use silex_core::java::{JavaRuntimeSource, inspect_java_executable};
use silex_core::net::validate_proxy_url;

use crate::infra::runtime::TokioRuntime;
use crate::state::{AppState, ToastKind};

/// 最小允许并发下载数。
pub(crate) const MIN_CONCURRENCY: usize = 1;
/// 最大允许并发下载数。
pub(crate) const MAX_CONCURRENCY: usize = 128;
/// 社区资源单页展示条数可选预设（Modrinth API 上限 100）。
pub(crate) const COMMUNITY_PAGE_SIZE_OPTIONS: &[u32] = &[10, 20, 30, 50, 100];
/// 社区资源单页最小展示条数。
pub(crate) const MIN_COMMUNITY_PAGE_SIZE: u32 = 1;
/// 社区资源单页最大展示条数。
pub(crate) const MAX_COMMUNITY_PAGE_SIZE: u32 = 100;

/// 将社区资源单页展示条数钳制在 Modrinth API 合法区间 `[1, 100]`。
pub(crate) const fn clamp_community_page_size(value: u32) -> u32 {
    if value < MIN_COMMUNITY_PAGE_SIZE {
        MIN_COMMUNITY_PAGE_SIZE
    } else if value > MAX_COMMUNITY_PAGE_SIZE {
        MAX_COMMUNITY_PAGE_SIZE
    } else {
        value
    }
}

/// 将用户调整的并发数钳制在合法区间 `[1, 128]`。
pub(crate) const fn clamp_concurrency(value: usize) -> usize {
    if value < MIN_CONCURRENCY {
        MIN_CONCURRENCY
    } else if value > MAX_CONCURRENCY {
        MAX_CONCURRENCY
    } else {
        value
    }
}

/// 校验自定义镜像基址 URL（要求 `http://` 或 `https://` 且包含非空主机名），并去除尾随斜杠。
pub(crate) fn validate_mirror_base_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or_else(|| t!("settings.mirror_invalid_url").to_string())?;
    let host = rest.split('/').next().unwrap_or("");
    if host.is_empty() || host.contains(char::is_whitespace) {
        return Err(t!("settings.mirror_invalid_url").to_string());
    }
    Ok(trimmed.to_owned())
}

/// 修改全局 [`AppConfig`] 并异步原子持久化至 `config.toml`。
pub(crate) fn update_and_persist_config(
    cx: &mut App,
    mutate: impl FnOnce(&mut AppConfig),
    success_toast: Option<String>,
) {
    let (snapshot, paths) = {
        let app = cx.global_mut::<AppState>();
        mutate(&mut app.config);
        (app.config.clone(), app.paths.clone())
    };
    cx.refresh_windows();

    let Some(p) = paths else {
        if let Some(msg) = success_toast {
            AppState::push_toast(cx, ToastKind::Success, msg);
        }
        return;
    };

    let config_file = p.config_file();
    let default_mc = p.default_minecraft_dir();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || {
            ConfigStore::new(config_file, default_mc).save(&snapshot)
        })
        .await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(()))) => {
                if let Some(msg) = success_toast {
                    AppState::push_toast(cx, ToastKind::Success, msg);
                }
            }
            Ok(Ok(Err(err))) => {
                AppState::push_toast(cx, ToastKind::Error, err.to_string());
            }
            _ => {}
        });
    })
    .detach();
}

/// 更新下载镜像策略并持久化（同步刷新共享图片缓存的镜像解析器）。
pub(crate) fn set_mirror_policy(cx: &mut App, policy: MirrorPolicy) {
    update_and_persist_config(
        cx,
        |cfg| cfg.mirror = policy,
        Some(t!("settings.saved_toast").to_string()),
    );
    cx.global_mut::<AppState>().rebuild_network_services();
}

/// 更新版本与加载器列表源策略并持久化。
pub(crate) fn set_version_list_mirror(cx: &mut App, mode: SourceMirrorMode) {
    update_and_persist_config(
        cx,
        |cfg| cfg.version_list_mirror = mode,
        Some(t!("settings.saved_toast").to_string()),
    );
    cx.global_mut::<AppState>().rebuild_network_services();
}

/// 更新「安装新实例后自动选定该实例」开关并持久化。
pub(crate) fn set_auto_select_new_instance(cx: &mut App, enabled: bool) {
    update_and_persist_config(cx, |cfg| cfg.auto_select_new_instance = enabled, None);
}

/// 更新社区资源（Modrinth）下载源策略并持久化（同步刷新共享图片缓存的镜像解析器）。
pub(crate) fn set_community_mirror(cx: &mut App, mode: SourceMirrorMode) {
    update_and_persist_config(
        cx,
        |cfg| cfg.community_mirror = mode,
        Some(t!("settings.saved_toast").to_string()),
    );
    cx.global_mut::<AppState>().rebuild_network_services();
}

/// 更新社区资源下载文件名格式并持久化。
pub(crate) fn set_community_file_name_format(cx: &mut App, format: CommunityFileNameFormat) {
    update_and_persist_config(
        cx,
        |cfg| cfg.community_file_name_format = format,
        Some(t!("settings.saved_toast").to_string()),
    );
}

/// 更新实例内容页模组管理展示样式并持久化。
pub(crate) fn set_mod_list_style(cx: &mut App, style: ModListStyle) {
    update_and_persist_config(
        cx,
        |cfg| cfg.mod_list_style = style,
        Some(t!("settings.saved_toast").to_string()),
    );
}

/// 更新社区资源单页展示条数，持久化到配置并立即同步刷新社区检索结果。
pub(crate) fn set_community_page_size(cx: &mut App, page_size: u32, show_toast: bool) {
    let clamped = clamp_community_page_size(page_size);
    let toast = show_toast.then(|| t!("settings.saved_toast").to_string());
    update_and_persist_config(cx, |cfg| cfg.community_page_size = clamped, toast);

    let community = crate::features::community::CommunityStoreGlobal::entity(cx);
    let should_reload = community.update(cx, |state, cx| {
        if state.limit == clamped {
            return false;
        }
        state.limit = clamped;
        state.offset = 0;
        cx.notify();
        state.loaded_project_type.is_some()
    });
    if should_reload {
        crate::features::community::core::actions::search_projects(cx, true);
    }
}

/// 更新最大并发下载数并持久化。
#[allow(dead_code)]
pub(crate) fn set_max_concurrency(cx: &mut App, count: usize) {
    let clamped = clamp_concurrency(count);
    update_and_persist_config(cx, |cfg| cfg.max_concurrent_downloads = clamped, None);
}

/// 更新网络代理策略（自定义模式先通过 `validate_proxy_url` 校验）并持久化（同步重建共享 HTTP 客户端）。
#[allow(dead_code)]
pub(crate) fn set_proxy_config(cx: &mut App, proxy: ProxyConfig) -> Result<(), String> {
    if let ProxyConfig::Custom { ref url } = proxy {
        validate_proxy_url(url).map_err(|_| t!("settings.proxy_invalid_url").to_string())?;
    }
    update_and_persist_config(
        cx,
        |cfg| cfg.proxy = proxy,
        Some(t!("settings.saved_toast").to_string()),
    );
    cx.global_mut::<AppState>().rebuild_network_services();
    Ok(())
}

/// 更新诊断日志开关并持久化。
pub(crate) fn set_diagnostic_log(cx: &mut App, enabled: bool) {
    update_and_persist_config(cx, |cfg| cfg.diagnostic_log = enabled, None);
}

/// 更新检查更新时是否包含预发布版本开关并持久化。
pub(crate) fn set_update_include_prerelease(cx: &mut App, include: bool) {
    update_and_persist_config(
        cx,
        |cfg| cfg.update_include_prerelease = Some(include),
        None,
    );
}

/// 更新全局 Java 自动匹配模式开关并持久化。
pub(crate) fn set_java_auto_select(cx: &mut App, auto_select: bool) {
    update_and_persist_config(cx, |cfg| cfg.java.auto_select = auto_select, None);
}

/// 切换为手动指定全局 Java 可执行文件路径并持久化。
pub(crate) fn set_selected_java_path(cx: &mut App, executable: PathBuf) {
    update_and_persist_config(
        cx,
        move |cfg| {
            cfg.java.auto_select = false;
            cfg.java.selected_java_path = Some(executable);
        },
        None,
    );
}

/// 更新托管 Java 运行时下载源偏好并持久化。
pub(crate) fn set_java_download_source(cx: &mut App, source: JavaRuntimeSource) {
    update_and_persist_config(cx, |cfg| cfg.java.download_source = source, None);
}

/// 异步验证用户手动选择的 `java.exe` 路径并将其并入已探测 Java 列表与持久化配置。
pub(crate) fn import_custom_java(cx: &mut App, executable: PathBuf) {
    let versions = crate::features::instances::InstanceStoreGlobal::entity(cx).clone();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || inspect_java_executable(&executable)).await
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Some(java))) => {
                let label = format!("Java {} ({})", java.major_version, java.raw_version);
                let exec_path = java.executable.clone();
                versions.update(cx, |state, cx| {
                    if !state.javas.iter().any(|j| j.executable == java.executable) {
                        state.javas.insert(0, java);
                    }
                    cx.notify();
                });
                update_and_persist_config(
                    cx,
                    move |cfg| {
                        if !cfg.java.custom_java_paths.contains(&exec_path) {
                            cfg.java.custom_java_paths.push(exec_path);
                        }
                    },
                    None,
                );
                AppState::push_toast(
                    cx,
                    ToastKind::Success,
                    format!("{}: {label}", t!("settings.java_imported")),
                );
            }
            Ok(Ok(None)) => {
                AppState::push_toast(
                    cx,
                    ToastKind::Warning,
                    t!("errors.java_mismatch").to_string(),
                );
            }
            _ => {}
        });
    })
    .detach();
}
