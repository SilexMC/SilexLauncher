//! 在线认证登录流编排（微软 Device Code / PKCE 与 Yggdrasil ALI 多角色选择）。

use std::time::Duration;

use gpui_kit::{App, AsyncApp, WeakEntity};
use rust_i18n::t;
use silex_core::CoreError;
use silex_core::auth::YggdrasilLoginOutcome;
use silex_core::auth::mc_authkit::microsoft::{MicrosoftAuthConfig, MicrosoftAuthStep};
use silex_core::net::{HttpClientOptions, build_http_client};
use tokio::sync::mpsc;
use uuid::Uuid;

use super::actions::{account_handles, finish_login_result, open_url, snapshot_from_service};
use super::{AccountStoreGlobal, AccountStoreState, AuthFlowState, DeviceCodeState};
use crate::app::AppState;
use crate::infra::config::resolve_microsoft_client_id;
use crate::infra::runtime::TokioRuntime;

enum DeviceCodeUiEvent {
    Prompt(DeviceCodeState),
    Step(String),
}

/// 启动微软 Device Code Flow 登录并实时回显设备码。
pub(crate) fn start_microsoft_device_code(cx: &mut App) {
    let Some((accounts, service)) = account_handles(cx) else {
        return;
    };
    let http_opts = HttpClientOptions::from_app_config(&cx.global::<AppState>().config);
    let client_id = resolve_microsoft_client_id();
    let (ui_tx, mut ui_rx) = mpsc::unbounded_channel::<DeviceCodeUiEvent>();
    let step_tx = ui_tx.clone();

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&http_opts)?;
        let mut svc = service.lock().await;
        let summary = svc
            .login_microsoft_device_code(
                client,
                MicrosoftAuthConfig::new(client_id),
                true,
                |prompt| {
                    let _ = ui_tx.send(DeviceCodeUiEvent::Prompt(DeviceCodeState {
                        user_code: prompt.user_code.clone(),
                        verification_uri: prompt.verification_uri.clone(),
                        step_label: t!("accounts.ms_waiting_verify").to_string(),
                    }));
                },
                |step| {
                    let _ = step_tx.send(DeviceCodeUiEvent::Step(ms_step_label(step)));
                },
            )
            .await?;
        Ok::<_, CoreError>((summary.username, snapshot_from_service(&svc)?))
    }) else {
        return;
    };

    accounts.update(cx, |state, cx| {
        let ui_task = cx.spawn(
            async move |weak: WeakEntity<AccountStoreState>, cx: &mut AsyncApp| {
                let pump_weak = weak.clone();
                let pump = cx.spawn(async move |cx: &mut AsyncApp| {
                    while let Some(ev) = ui_rx.recv().await {
                        let _ = pump_weak.update(cx, |s, cx| {
                            match ev {
                                DeviceCodeUiEvent::Prompt(dc) => {
                                    s.auth_flow = AuthFlowState::DeviceCode(dc);
                                }
                                DeviceCodeUiEvent::Step(label) => {
                                    if let Some(dc) = s.auth_flow.device_code_mut() {
                                        dc.step_label = label;
                                    }
                                }
                            }
                            cx.notify();
                        });
                    }
                });
                let result = task.await;
                drop(pump);
                finish_login_result(result, &weak, cx);
            },
        );
        state.bind_auth_task(ui_task, cx);
    });
}

/// 启动微软浏览器 PKCE 本地回环登录。
pub(crate) fn start_microsoft_pkce(cx: &mut App) {
    let Some((accounts, service)) = account_handles(cx) else {
        return;
    };
    let http_opts = HttpClientOptions::from_app_config(&cx.global::<AppState>().config);
    let client_id = resolve_microsoft_client_id();
    let (url_tx, mut url_rx) = mpsc::unbounded_channel::<String>();

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&http_opts)?;
        let mut svc = service.lock().await;
        let summary = svc
            .login_microsoft_pkce_loopback(
                client,
                MicrosoftAuthConfig::new(client_id),
                silex_core::auth::MicrosoftPkceLoopbackOptions {
                    callback_port: 0,
                    callback_path: "/callback",
                    timeout: Duration::from_secs(300),
                    set_active: true,
                },
                |authorize_url| {
                    let _ = url_tx.send(authorize_url.to_owned());
                },
                |_| {},
            )
            .await?;
        Ok::<_, CoreError>((summary.username, snapshot_from_service(&svc)?))
    }) else {
        return;
    };

    accounts.update(cx, |state, cx| {
        let ui_task = cx.spawn(
            async move |weak: WeakEntity<AccountStoreState>, cx: &mut AsyncApp| {
                let pump_weak = weak.clone();
                let pump = cx.spawn(async move |cx: &mut AsyncApp| {
                    while let Some(url) = url_rx.recv().await {
                        let _ = pump_weak.update(cx, |s, cx| {
                            open_url(cx, &url);
                            s.auth_flow = AuthFlowState::PkceWaiting(url);
                            cx.notify();
                        });
                    }
                });
                let result = task.await;
                drop(pump);
                finish_login_result(result, &weak, cx);
            },
        );
        state.bind_auth_task(ui_task, cx);
    });
}

/// 启动 Yggdrasil / ALI 外置登录（支持单角色直登与多角色二次选择）。
pub(crate) fn start_yggdrasil_login(
    cx: &mut App,
    server_url: String,
    username: String,
    password: String,
) {
    let accounts = AccountStoreGlobal::entity(cx);
    if server_url.trim().is_empty() || username.trim().is_empty() || password.is_empty() {
        accounts.update(cx, |s, cx| {
            s.fail_auth_flow(t!("accounts.yggdrasil_incomplete").to_string(), false, cx);
        });
        return;
    }
    let Some((_, service)) = account_handles(cx) else {
        return;
    };
    let http_opts = HttpClientOptions::from_app_config(&cx.global::<AppState>().config);

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&http_opts)?;
        let mut svc = service.lock().await;
        let outcome = svc
            .login_yggdrasil(client, server_url.trim(), username.trim(), &password, true)
            .await?;
        match outcome {
            YggdrasilLoginOutcome::Authenticated(summary) => {
                Ok::<_, CoreError>(Ok((summary.username, snapshot_from_service(&svc)?)))
            }
            YggdrasilLoginOutcome::NeedsProfileSelection(pending) => Ok(Err(pending)),
        }
    }) else {
        return;
    };

    accounts.update(cx, |state, cx| {
        let ui_task = cx.spawn(
            async move |weak: WeakEntity<AccountStoreState>, cx: &mut AsyncApp| match task.await {
                Ok(Ok(Ok(done))) => finish_login_result(Ok(Ok(done)), &weak, cx),
                Ok(Ok(Err(pending))) => {
                    let _ = weak.update(cx, |s, cx| {
                        s.auth_flow = AuthFlowState::PendingYggdrasil(pending);
                        cx.notify();
                    });
                }
                Ok(Err(err)) => finish_login_result(Ok(Err(err)), &weak, cx),
                Err(err) => finish_login_result(Err(err), &weak, cx),
            },
        );
        state.bind_auth_task(ui_task, cx);
    });
}

/// 完成 Yggdrasil 多角色选择并入库。
pub(crate) fn select_yggdrasil_profile(cx: &mut App, profile_id: Uuid) {
    let Some((accounts, service)) = account_handles(cx) else {
        return;
    };
    let Some(pending) = accounts.read(cx).auth_flow.pending_yggdrasil().cloned() else {
        return;
    };
    let http_opts = HttpClientOptions::from_app_config(&cx.global::<AppState>().config);

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let client = build_http_client(&http_opts)?;
        let mut svc = service.lock().await;
        let summary = svc
            .complete_yggdrasil_profile_selection(&client, pending, profile_id, true)
            .await?;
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

fn ms_step_label(step: MicrosoftAuthStep) -> String {
    match step {
        MicrosoftAuthStep::ExchangingOAuthToken => t!("accounts.ms_step_oauth").to_string(),
        MicrosoftAuthStep::AuthenticatingXboxLive | MicrosoftAuthStep::AuthorizingXsts => {
            t!("accounts.ms_step_xbox").to_string()
        }
        MicrosoftAuthStep::FetchingProfile => t!("accounts.ms_step_profile").to_string(),
        _ => t!("common.loading").to_string(),
    }
}
