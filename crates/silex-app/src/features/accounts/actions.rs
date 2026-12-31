//! 账号域基础 CRUD、会话刷新与错误本地化控制器。

use std::sync::Arc;

use gpui_kit::{App, AsyncApp, Entity, WeakEntity};
use rust_i18n::t;
use silex_core::CoreError;
use silex_core::auth::mc_authkit::microsoft::MicrosoftAuthConfig;
use silex_core::auth::mc_authkit::{AuthError, XstsErrorCode};
use silex_core::auth::{
    AccountKind, AccountService, AccountSummary, DEFAULT_TOKEN_REFRESH_LEEWAY, VaultMode,
};
use silex_core::net::{HttpClientOptions, build_http_client};
use tokio::sync::Mutex;
use uuid::Uuid;

use super::{AccountMenuView, AccountStoreGlobal, AccountStoreState, skin_cache};
use crate::app::{AppState, ToastKind};
use crate::infra::config::resolve_microsoft_client_id;
use crate::infra::runtime::TokioRuntime;

/// 账号列表快照元组（账号列表、活跃 ID、当前凭据库模式）。
pub(crate) type AccountSnapshot = (Vec<AccountSummary>, Option<Uuid>, VaultMode);

/// 从存储加载全部账号摘要快照并刷新状态实体。
pub(crate) fn load_accounts(cx: &mut App) {
    let Some((accounts, service)) = account_handles(cx) else {
        return;
    };
    let Some(task) = TokioRuntime::spawn(cx, async move {
        let svc = service.lock().await;
        snapshot_from_service(&svc)
    }) else {
        return;
    };

    accounts.update(cx, |_, cx| {
        cx.spawn(
            async move |weak: WeakEntity<AccountStoreState>, cx: &mut AsyncApp| {
                if let Ok(Ok((list, active, mode))) = task.await {
                    let _ = weak.update(cx, |state, cx| {
                        state.apply_snapshot(list, active, mode, cx);
                    });
                    cx.update(skin_cache::prefetch_account_skins);
                }
            },
        )
        .detach();
    });
}

/// 切换活跃账号并原子持久化。
pub(crate) fn select_active_account(cx: &mut App, record_id: Uuid) {
    let Some((accounts, service)) = account_handles(cx) else {
        return;
    };
    let Some(task) = TokioRuntime::spawn(cx, async move {
        let mut svc = service.lock().await;
        let selected = svc.set_active_account(record_id)?;
        Ok::<_, CoreError>((selected.username, snapshot_from_service(&svc)?))
    }) else {
        return;
    };

    accounts.update(cx, |_, cx| {
        cx.spawn(
            async move |weak: WeakEntity<AccountStoreState>, cx: &mut AsyncApp| {
                if let Ok(Ok((username, (list, active, mode)))) = task.await {
                    let _ = weak.update(cx, |state, cx| {
                        state.apply_snapshot(list, active, mode, cx);
                        state.set_menu_view(AccountMenuView::Main, cx);
                    });
                    cx.update(|cx| {
                        AppState::push_toast(
                            cx,
                            ToastKind::Success,
                            format!("{}: {username}", t!("accounts.switch_account")),
                        );
                    });
                }
            },
        )
        .detach();
    });
}

/// 删除指定账号并联动清理 OS Keyring 关联分片。
pub(crate) fn remove_account(cx: &mut App, record_id: Uuid) {
    let Some((accounts, service)) = account_handles(cx) else {
        return;
    };
    let Some(task) = TokioRuntime::spawn(cx, async move {
        let mut svc = service.lock().await;
        let removed = svc.remove_account(record_id)?;
        Ok::<_, CoreError>((removed.map(|a| a.username), snapshot_from_service(&svc)?))
    }) else {
        return;
    };

    accounts.update(cx, |_, cx| {
        cx.spawn(
            async move |weak: WeakEntity<AccountStoreState>, cx: &mut AsyncApp| match task.await {
                Ok(Ok((removed_name, (list, active, mode)))) => {
                    let _ = weak.update(cx, |state, cx| {
                        state.apply_snapshot(list, active, mode, cx);
                        state.close_menu(cx);
                    });
                    if let Some(name) = removed_name {
                        cx.update(|cx| {
                            AppState::push_toast(
                                cx,
                                ToastKind::Info,
                                format!("{}: {name}", t!("accounts.remove")),
                            );
                        });
                    }
                }
                Ok(Err(err)) => push_error_toast(cx, localize_auth_error(&err)),
                Err(err) => push_error_toast(cx, err.to_string()),
            },
        )
        .detach();
    });
}

/// 刷新当前活跃账号会话（微软静默续期 / Yggdrasil validate+refresh / 离线重载）。
pub(crate) fn refresh_active_account(cx: &mut App) {
    let Some((accounts, service)) = account_handles(cx) else {
        return;
    };
    let Some(active) = accounts.read(cx).active_account().cloned() else {
        return;
    };
    let http_opts = HttpClientOptions::from_app_config(&cx.global::<AppState>().config);
    let client_id = resolve_microsoft_client_id();

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let mut svc = service.lock().await;
        match active.kind {
            AccountKind::Offline => {}
            AccountKind::Microsoft => {
                let client = build_http_client(&http_opts)?;
                svc.ensure_microsoft_session_fresh(
                    active.record_id,
                    client,
                    MicrosoftAuthConfig::new(client_id),
                    DEFAULT_TOKEN_REFRESH_LEEWAY,
                    |_| {},
                )
                .await?;
            }
            AccountKind::Yggdrasil { .. } => {
                let client = build_http_client(&http_opts)?;
                svc.ensure_yggdrasil_session_fresh(active.record_id, client)
                    .await?;
            }
        }
        Ok::<_, CoreError>((active.username, snapshot_from_service(&svc)?))
    }) else {
        return;
    };

    accounts.update(cx, |state, cx| {
        state.close_menu(cx);
        let refreshed_id = active.record_id;
        let ui_task = cx.spawn(
            async move |weak: WeakEntity<AccountStoreState>, cx: &mut AsyncApp| match task.await {
                Ok(Ok((name, (list, active, mode)))) => {
                    let _ = weak.update(cx, |state, cx| {
                        state.apply_snapshot(list, active, mode, cx);
                        state.finish_auth_flow(false, cx);
                    });
                    cx.update(|cx| {
                        skin_cache::invalidate_account_skin(cx, refreshed_id);
                        skin_cache::prefetch_account_skins(cx);
                        AppState::push_toast(
                            cx,
                            ToastKind::Success,
                            format!("{}: {name}", t!("accounts.refresh")),
                        );
                    });
                }
                Ok(Err(err)) => {
                    let msg = localize_auth_error(&err);
                    let kr = matches!(err, CoreError::KeyringUnavailable { .. });
                    let _ = weak.update(cx, |s, cx| s.fail_auth_flow(msg.clone(), kr, cx));
                    push_error_toast(cx, msg);
                }
                Err(err) => push_error_toast(cx, err.to_string()),
            },
        );
        state.bind_auth_task(ui_task, cx);
    });
}

/// 添加离线账号（UUIDv3）。
pub(crate) fn add_offline_account(cx: &mut App, username: &str) {
    let trimmed = username.trim().to_owned();
    if trimmed.is_empty() {
        let accounts = AccountStoreGlobal::entity(cx);
        accounts.update(cx, |s, cx| {
            s.fail_auth_flow(t!("accounts.offline_empty_error").to_string(), false, cx);
        });
        return;
    }
    let Some((accounts, service)) = account_handles(cx) else {
        return;
    };

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let mut svc = service.lock().await;
        let summary = svc.add_offline_account(trimmed, true)?;
        Ok::<_, CoreError>((summary.username, snapshot_from_service(&svc)?))
    }) else {
        return;
    };

    accounts.update(cx, |state, cx| {
        let ui_task = cx.spawn(
            async move |weak: WeakEntity<AccountStoreState>, cx: &mut AsyncApp| {
                finish_login_result(task.await, &weak, cx);
            },
        );
        state.bind_auth_task(ui_task, cx);
    });
}

/// 在 OS Keyring 不可用时显式切换为内存临时会话（严禁回退明文落盘）。
pub(crate) fn enable_in_memory_session(cx: &mut App) {
    let Some((accounts, service)) = account_handles(cx) else {
        return;
    };
    let Some(task) = TokioRuntime::spawn(cx, async move {
        let mut svc = service.lock().await;
        svc.switch_to_in_memory_session()?;
        snapshot_from_service(&svc)
    }) else {
        return;
    };

    accounts.update(cx, |_, cx| {
        cx.spawn(
            async move |weak: WeakEntity<AccountStoreState>, cx: &mut AsyncApp| match task.await {
                Ok(Ok((list, active, mode))) => {
                    let _ = weak.update(cx, |s, cx| {
                        s.apply_snapshot(list, active, mode, cx);
                        s.last_error = None;
                        cx.notify();
                    });
                    cx.update(|cx| {
                        AppState::push_toast(
                            cx,
                            ToastKind::Warning,
                            t!("accounts.keyring_unavailable").to_string(),
                        );
                    });
                }
                Ok(Err(err)) => {
                    let msg = localize_auth_error(&err);
                    let _ = weak.update(cx, |s, cx| {
                        s.last_error = Some(msg.clone());
                        cx.notify();
                    });
                    push_error_toast(cx, msg);
                }
                Err(err) => {
                    let msg = err.to_string();
                    let _ = weak.update(cx, |s, cx| {
                        s.last_error = Some(msg.clone());
                        cx.notify();
                    });
                    push_error_toast(cx, msg);
                }
            },
        )
        .detach();
    });
}

/// 使用 GPUI 原生平台接口打开外部 URL（绕过 Windows `cmd /C start`，避免 `&` 查询参数被截断或注入）。
pub(crate) fn open_url(cx: &mut App, url: &str) {
    cx.open_url(url);
}

/// 将认证相关的 [`CoreError`]（含 `XstsErrorCode` 与 `KeyringUnavailable`）映射为友好本地化文案。
pub fn localize_auth_error(err: &CoreError) -> String {
    match err {
        CoreError::KeyringUnavailable { .. } => t!("errors.keyring_unavailable").to_string(),
        CoreError::Vault {
            kind: silex_core::VaultErrorKind::Corrupted,
            ..
        } => t!("errors.vault_corrupted").to_string(),
        CoreError::Auth(auth_err) => match auth_err {
            AuthError::Xsts(XstsErrorCode::NoXboxAccount) => t!("errors.xsts_no_xbox").to_string(),
            AuthError::Xsts(XstsErrorCode::ChildAccountNeedsFamilyConsent) => {
                t!("errors.xsts_underage").to_string()
            }
            AuthError::Xsts(XstsErrorCode::RegionUnavailable) => {
                t!("errors.xsts_region_blocked").to_string()
            }
            AuthError::Xsts(XstsErrorCode::AdultVerificationRequired { .. }) => {
                t!("errors.xsts_adult_verify").to_string()
            }
            AuthError::NoGameOwnership => t!("errors.no_game_ownership").to_string(),
            AuthError::Yggdrasil { message, .. } if !message.is_empty() => message.clone(),
            AuthError::OAuth2 { description, .. } if !description.is_empty() => description.clone(),
            AuthError::Http(_) => t!("errors.network_failed").to_string(),
            other => other.to_string(),
        },
        other => other.to_string(),
    }
}

/// 获取全局账号状态实体与核心认证服务句柄。
pub(crate) fn account_handles(
    cx: &App,
) -> Option<(Entity<AccountStoreState>, Arc<Mutex<AccountService>>)> {
    let app = cx.global::<AppState>();
    Some((
        AccountStoreGlobal::entity(cx),
        app.account_service.as_ref().map(Arc::clone)?,
    ))
}

/// 从持久化索引与凭据库构造账号状态快照。
pub(crate) fn snapshot_from_service(svc: &AccountService) -> silex_core::Result<AccountSnapshot> {
    let index = svc.load_index()?.index;
    Ok((index.accounts, index.active_account_id, svc.vault_mode()))
}

/// 统一处理异步登录任务终态并刷新账号列表与提示。
pub(crate) fn finish_login_result(
    result: Result<silex_core::Result<(String, AccountSnapshot)>, tokio::task::JoinError>,
    weak: &WeakEntity<AccountStoreState>,
    cx: &mut AsyncApp,
) {
    match result {
        Ok(Ok((username, (list, active, mode)))) => {
            let _ = weak.update(cx, |s, cx| {
                s.apply_snapshot(list, active, mode, cx);
                s.finish_auth_flow(true, cx);
            });
            cx.update(|cx| {
                skin_cache::prefetch_account_skins(cx);
                AppState::push_toast(
                    cx,
                    ToastKind::Success,
                    format!("{}: {username}", t!("accounts.add_account")),
                );
            });
        }
        Ok(Err(err)) => {
            let msg = localize_auth_error(&err);
            let kr = matches!(err, CoreError::KeyringUnavailable { .. });
            let _ = weak.update(cx, |s, cx| s.fail_auth_flow(msg, kr, cx));
        }
        Err(err) => {
            let _ = weak.update(cx, |s, cx| s.fail_auth_flow(err.to_string(), false, cx));
        }
    }
}

fn push_error_toast(cx: &mut AsyncApp, msg: String) {
    cx.update(|cx| {
        AppState::push_toast(cx, ToastKind::Error, msg);
    });
}
