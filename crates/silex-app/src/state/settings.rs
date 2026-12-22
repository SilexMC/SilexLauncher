//! 全局设置页持久化动作、输入校验与外部 Java 运行时验证。

use std::path::PathBuf;

use gpui_kit::{App, AsyncApp};
use rust_i18n::t;
use silex_core::config::{AppConfig, ConfigStore, IsolationPolicy, MirrorPolicy, ProxyConfig};
use silex_core::java::inspect_java_executable;
use silex_core::net::validate_proxy_url;

use crate::runtime::TokioRuntime;
use crate::state::{AppState, ToastKind};

/// 最小允许并发下载数。
pub(crate) const MIN_CONCURRENCY: usize = 1;
/// 最大允许并发下载数。
pub(crate) const MAX_CONCURRENCY: usize = 128;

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

/// 切换全局版本隔离策略，持久化并刷新本地实例扫描结果。
pub(crate) fn set_global_isolation(cx: &mut App, isolation: IsolationPolicy) {
    update_and_persist_config(
        cx,
        |cfg| cfg.isolation = isolation,
        Some(t!("settings.saved_toast").to_string()),
    );
    let (mc_dir, versions) = {
        let app = cx.global::<AppState>();
        (app.config.minecraft_dir.clone(), app.versions.clone())
    };
    versions.update(cx, |state, cx| {
        state.refresh_instances(mc_dir, isolation, cx);
    });
}

/// 更新下载镜像策略并持久化。
pub(crate) fn set_mirror_policy(cx: &mut App, policy: MirrorPolicy) {
    update_and_persist_config(
        cx,
        |cfg| cfg.mirror = policy,
        Some(t!("settings.saved_toast").to_string()),
    );
}

/// 更新最大并发下载数并持久化。
pub(crate) fn set_max_concurrency(cx: &mut App, count: usize) {
    let clamped = clamp_concurrency(count);
    update_and_persist_config(cx, |cfg| cfg.max_concurrent_downloads = clamped, None);
}

/// 更新网络代理策略（自定义模式先通过 `validate_proxy_url` 校验）并持久化。
pub(crate) fn set_proxy_config(cx: &mut App, proxy: ProxyConfig) -> Result<(), String> {
    if let ProxyConfig::Custom { ref url } = proxy {
        validate_proxy_url(url).map_err(|_| t!("settings.proxy_invalid_url").to_string())?;
    }
    update_and_persist_config(
        cx,
        |cfg| cfg.proxy = proxy,
        Some(t!("settings.saved_toast").to_string()),
    );
    Ok(())
}

/// 异步验证用户手动选择的 `java.exe` 路径并将其并入已探测 Java 列表。
pub(crate) fn import_custom_java(cx: &mut App, executable: PathBuf) {
    let versions = cx.global::<AppState>().versions.clone();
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
                versions.update(cx, |state, cx| {
                    if !state.javas.iter().any(|j| j.executable == java.executable) {
                        state.javas.insert(0, java);
                    }
                    cx.notify();
                });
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
