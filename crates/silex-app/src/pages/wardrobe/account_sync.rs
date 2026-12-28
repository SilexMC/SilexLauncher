//! 3D 皮肤衣柜与当前活跃账号（Microsoft 正版 / Yggdrasil 外置）的异步皮肤/披风同步与上传逻辑。

use std::sync::Arc;

use gpui_kit::Context;
use rust_i18n::t;
use silex_core::auth::{AccountKind, AccountSummary};
use silex_core::skin::{
    SkinModelVariant, download_cape_texture, download_texture_bytes, fetch_remote_profile_skins,
    set_microsoft_active_cape, upload_skin_to_account,
};
use uuid::Uuid;

use super::WardrobePage;
use super::account_bar::active_account_summary;
use crate::features::accounts::{actions as account_actions, skin_cache};
use crate::infra::runtime::TokioRuntime;
use crate::state::{AppState, ToastKind};

struct OnlineAccountContext {
    account: AccountSummary,
    http_client: reqwest::Client,
    account_service: Option<Arc<tokio::sync::Mutex<silex_core::auth::AccountService>>>,
}

fn resolve_online_account(
    notify_user: bool,
    cx: &mut Context<WardrobePage>,
) -> Option<OnlineAccountContext> {
    let Some(account) = active_account_summary(cx) else {
        if notify_user {
            AppState::push_toast(
                cx,
                ToastKind::Warning,
                t!("wardrobe.no_active_account").to_string(),
            );
        }
        return None;
    };
    if matches!(account.kind, AccountKind::Offline) {
        if notify_user {
            AppState::push_toast(
                cx,
                ToastKind::Info,
                t!("wardrobe.offline_sync_hint").to_string(),
            );
        }
        return None;
    }
    let app = cx.try_global::<AppState>()?;
    Some(OnlineAccountContext {
        account,
        http_client: app.http_client.clone(),
        account_service: app.account_service.clone(),
    })
}

impl WardrobePage {
    /// 当检测到当前活跃账号发生变化时，自动静默同步一次远端皮肤与披风，或恢复离线账号已绑定的本地皮肤。
    pub(super) fn sync_if_account_changed(&mut self, cx: &mut Context<Self>) {
        let current_id = active_account_summary(cx).map(|a| a.record_id);
        if self.synced_account_id == current_id {
            return;
        }
        self.synced_account_id = current_id;
        self.account_applied_skin_id = None;
        self.account_applied_variant = None;
        self.remote_upload_supported = None;
        self.remote_capes.clear();
        self.active_cape_id = None;

        if let Some(acc) = active_account_summary(cx) {
            if !matches!(acc.kind, AccountKind::Offline) {
                self.sync_active_account(false, cx);
            } else {
                self.viewport.update(cx, |vp, cx| vp.set_cape(None, cx));
                if let Some(bound_id) = acc.offline_skin_id
                    && let Some(skin) = self.skins.iter().find(|s| s.id == bound_id).cloned()
                {
                    let variant = acc.offline_skin_variant.unwrap_or(skin.variant);
                    self.account_applied_skin_id = Some(bound_id);
                    self.account_applied_variant = Some(variant);
                    self.selected_id = Some(bound_id);
                    self.apply_skin_to_viewport(bound_id, cx);
                    self.viewport.update(cx, |vp, cx| {
                        vp.set_variant(silex_skin::SkinVariant::from(variant), cx);
                    });
                }
            }
        } else {
            self.viewport.update(cx, |vp, cx| vp.set_cape(None, cx));
        }
    }

    /// 从当前活跃的正版/外置账号拉取皮肤与披风，同步到本地衣柜与 3D 视口。
    pub(super) fn sync_active_account(&mut self, notify_user: bool, cx: &mut Context<Self>) {
        if self.syncing_account {
            return;
        }
        let Some(ctx) = resolve_online_account(notify_user, cx) else {
            return;
        };
        let Some(store) = self.store.clone() else {
            return;
        };

        self.syncing_account = true;
        cx.notify();

        let record_id = ctx.account.record_id;
        let username = ctx.account.username;
        let kind = ctx.account.kind;
        let profile_uuid = ctx.account.profile_uuid;
        let http_client = ctx.http_client;
        let account_service = ctx.account_service;

        let Some(bg_task) = TokioRuntime::spawn(cx, async move {
            let access_token = load_access_token(account_service, record_id).await;
            let profile = fetch_remote_profile_skins(
                &http_client,
                &kind,
                profile_uuid,
                access_token.as_deref(),
            )
            .await?;

            let mut synced_skin_id: Option<Uuid> = None;
            if let Some(skin_url) = profile.skin_url.as_deref() {
                let png_bytes = download_texture_bytes(&http_client, skin_url).await?;
                let store_clone = store.clone();
                let skin_name = username.clone();
                let variant = profile.skin_variant;
                let outcome = tokio::task::spawn_blocking(move || {
                    store_clone.sync_account_skin_bytes(skin_name, &png_bytes, variant)
                })
                .await
                .map_err(|err| silex_core::CoreError::InvalidMetadata {
                    detail: err.to_string(),
                })??;
                synced_skin_id = Some(outcome.skin.id);
            }

            let active_cape = profile.active_cape().cloned();
            let cape_texture = if let Some(cape) = active_cape.as_ref() {
                download_cape_texture(&http_client, &cape.url).await.ok()
            } else {
                None
            };

            let reloaded_skins = store.load_skins().ok();
            Ok::<_, silex_core::CoreError>((
                synced_skin_id,
                profile.skin_variant,
                profile.uploadable_skin,
                reloaded_skins,
                profile.capes,
                active_cape.and_then(|c| c.id),
                cape_texture,
            ))
        }) else {
            self.syncing_account = false;
            cx.notify();
            return;
        };

        cx.spawn(async move |this, cx| {
            let result = bg_task.await;
            let _ = this.update(cx, |page, cx| {
                page.syncing_account = false;
                match result {
                    Ok(Ok((
                        synced_id,
                        synced_variant,
                        uploadable_skin,
                        reloaded,
                        capes,
                        active_cape_id,
                        cape_tex,
                    ))) => {
                        if let Some(list) = reloaded {
                            page.skins = list;
                        }
                        page.remote_capes = capes;
                        page.active_cape_id = active_cape_id;
                        page.account_applied_skin_id = synced_id;
                        page.account_applied_variant = synced_id.map(|_| synced_variant);
                        page.remote_upload_supported = Some(uploadable_skin);

                        if let Some(tex) = cape_tex {
                            page.viewport.update(cx, |vp, cx| {
                                vp.set_cape(Some(tex), cx);
                                vp.set_cape_enabled(true, cx);
                            });
                        }

                        if let Some(id) = synced_id {
                            page.selected_id = Some(id);
                            page.apply_skin_to_viewport(id, cx);
                        }
                        page.schedule_missing_previews(cx);

                        if notify_user {
                            AppState::push_toast(
                                cx,
                                ToastKind::Success,
                                t!("wardrobe.toast_sync_success").to_string(),
                            );
                        }
                    }
                    Ok(Err(err)) => {
                        if notify_user {
                            AppState::push_toast(
                                cx,
                                ToastKind::Error,
                                format!("{}: {err}", t!("wardrobe.toast_sync_failed")),
                            );
                        }
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 将当前衣柜正在预览的皮肤（含 Classic/Slim 变体）一键应用到当前活跃账号
    /// （正版/外置账号上传至远端；离线账号绑定到本地账号配置并用于头像展示与游戏内注入）。
    pub(super) fn apply_selected_skin_to_account(&mut self, cx: &mut Context<Self>) {
        if self.uploading_skin {
            return;
        }
        let Some(selected_id) = self.selected_id else {
            return;
        };
        let variant = SkinModelVariant::from(self.viewport.read(cx).variant());

        if let Some(account) = active_account_summary(cx)
            && matches!(account.kind, AccountKind::Offline)
        {
            self.apply_selected_skin_to_offline_account(account, selected_id, variant, cx);
            return;
        }

        let Some(ctx) = resolve_online_account(true, cx) else {
            return;
        };
        let Some(skin) = self.skins.iter().find(|s| s.id == selected_id).cloned() else {
            return;
        };
        let Some(store) = self.store.clone() else {
            return;
        };

        self.uploading_skin = true;
        cx.notify();

        let record_id = ctx.account.record_id;
        let kind = ctx.account.kind;
        let profile_uuid = ctx.account.profile_uuid;
        let http_client = ctx.http_client;
        let account_service = ctx.account_service;

        let Some(bg_task) = TokioRuntime::spawn(cx, async move {
            let token = load_access_token(account_service, record_id)
                .await
                .filter(|t| !t.trim().is_empty())
                .ok_or_else(|| silex_core::CoreError::InvalidConfig {
                    detail: "missing access token, please refresh account".to_string(),
                })?;

            let png_bytes = tokio::task::spawn_blocking(move || store.read_skin_png_bytes(&skin))
                .await
                .map_err(|err| silex_core::CoreError::InvalidMetadata {
                    detail: err.to_string(),
                })??;

            upload_skin_to_account(
                &http_client,
                &kind,
                profile_uuid,
                &token,
                png_bytes,
                variant,
            )
            .await
        }) else {
            self.uploading_skin = false;
            cx.notify();
            return;
        };

        cx.spawn(async move |this, cx| {
            let result = bg_task.await;
            let _ = this.update(cx, |page, cx| {
                page.uploading_skin = false;
                match result {
                    Ok(Ok(())) => {
                        page.account_applied_skin_id = Some(selected_id);
                        page.account_applied_variant = Some(variant);
                        AppState::push_toast(
                            cx,
                            ToastKind::Success,
                            t!("wardrobe.toast_apply_success").to_string(),
                        );
                        skin_cache::invalidate_account_skin(cx, record_id);
                        skin_cache::prefetch_account_skins(cx);
                    }
                    Ok(Err(silex_core::CoreError::SkinUploadUnsupported { .. })) => {
                        page.remote_upload_supported = Some(false);
                        AppState::push_toast(
                            cx,
                            ToastKind::Warning,
                            t!("wardrobe.toast_apply_unsupported").to_string(),
                        );
                    }
                    Ok(Err(err)) => {
                        AppState::push_toast(
                            cx,
                            ToastKind::Error,
                            format!("{}: {err}", t!("wardrobe.toast_apply_failed")),
                        );
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 将当前选中的本地皮肤绑定到离线账号，并持久化至账号索引与刷新头像缓存。
    fn apply_selected_skin_to_offline_account(
        &mut self,
        account: AccountSummary,
        skin_id: Uuid,
        variant: SkinModelVariant,
        cx: &mut Context<Self>,
    ) {
        let Some((accounts_entity, service)) = account_actions::account_handles(cx) else {
            return;
        };
        let record_id = account.record_id;
        self.uploading_skin = true;
        cx.notify();

        let Some(bg_task) = TokioRuntime::spawn(cx, async move {
            let mut svc = service.lock().await;
            svc.set_offline_skin(record_id, Some(skin_id), Some(variant))?;
            account_actions::snapshot_from_service(&svc)
        }) else {
            self.uploading_skin = false;
            cx.notify();
            return;
        };

        cx.spawn(async move |this, cx| {
            let result = bg_task.await;
            let _ = this.update(cx, |page, cx| {
                page.uploading_skin = false;
                match result {
                    Ok(Ok((list, active, mode))) => {
                        accounts_entity.update(cx, |state, cx| {
                            state.apply_snapshot(list, active, mode, cx);
                        });
                        page.account_applied_skin_id = Some(skin_id);
                        page.account_applied_variant = Some(variant);
                        skin_cache::invalidate_account_skin(cx, record_id);
                        skin_cache::prefetch_account_skins(cx);
                        AppState::push_toast(
                            cx,
                            ToastKind::Success,
                            t!("wardrobe.toast_apply_success").to_string(),
                        );
                    }
                    Ok(Err(err)) => {
                        AppState::push_toast(
                            cx,
                            ToastKind::Error,
                            format!("{}: {err}", t!("wardrobe.toast_apply_failed")),
                        );
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 当被删除的本地皮肤正好是当前离线账号已绑定的皮肤时，清除离线账号绑定并刷新头像缓存。
    pub(super) fn clear_offline_skin_if_bound(&mut self, skin_id: Uuid, cx: &mut Context<Self>) {
        let Some(account) = active_account_summary(cx) else {
            return;
        };
        if !matches!(account.kind, AccountKind::Offline) || account.offline_skin_id != Some(skin_id)
        {
            return;
        }
        self.account_applied_skin_id = None;
        self.account_applied_variant = None;

        let Some((accounts_entity, service)) = account_actions::account_handles(cx) else {
            return;
        };
        let record_id = account.record_id;
        let Some(bg_task) = TokioRuntime::spawn(cx, async move {
            let mut svc = service.lock().await;
            svc.set_offline_skin(record_id, None, None)?;
            account_actions::snapshot_from_service(&svc)
        }) else {
            return;
        };

        cx.spawn(async move |_, cx| {
            if let Ok(Ok((list, active, mode))) = bg_task.await {
                cx.update(|cx| {
                    accounts_entity.update(cx, |state, cx| {
                        state.apply_snapshot(list, active, mode, cx);
                    });
                    skin_cache::invalidate_account_skin(cx, record_id);
                });
            }
        })
        .detach();
    }

    /// 切换或隐藏正版账号的激活披风，并同步更新左侧 3D 视口展示。
    pub(super) fn select_microsoft_cape(
        &mut self,
        cape_id: Option<String>,
        cape_url: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(ctx) = resolve_online_account(false, cx) else {
            return;
        };
        if !matches!(ctx.account.kind, AccountKind::Microsoft) {
            return;
        }
        let record_id = ctx.account.record_id;
        let http_client = ctx.http_client;
        let account_service = ctx.account_service;
        let next_cape_id = cape_id.clone();

        let Some(bg_task) = TokioRuntime::spawn(cx, async move {
            let token = load_access_token(account_service, record_id)
                .await
                .filter(|t| !t.trim().is_empty())
                .ok_or_else(|| silex_core::CoreError::InvalidConfig {
                    detail: "missing access token".to_string(),
                })?;

            set_microsoft_active_cape(&http_client, &token, cape_id.as_deref()).await?;

            let cape_tex = if let Some(url) = cape_url.as_deref() {
                download_cape_texture(&http_client, url).await.ok()
            } else {
                None
            };
            Ok::<_, silex_core::CoreError>(cape_tex)
        }) else {
            return;
        };

        cx.spawn(async move |this, cx| {
            let result = bg_task.await;
            let _ = this.update(cx, |page, cx| {
                match result {
                    Ok(Ok(cape_tex)) => {
                        page.active_cape_id = next_cape_id.clone();
                        if let Some(tex) = cape_tex {
                            page.viewport.update(cx, |vp, cx| {
                                vp.set_cape(Some(tex), cx);
                                vp.set_cape_enabled(true, cx);
                            });
                        } else {
                            page.viewport.update(cx, |vp, cx| {
                                vp.set_cape_enabled(false, cx);
                            });
                        }
                        AppState::push_toast(
                            cx,
                            ToastKind::Success,
                            t!("wardrobe.toast_cape_updated").to_string(),
                        );
                    }
                    Ok(Err(err)) => {
                        AppState::push_toast(
                            cx,
                            ToastKind::Error,
                            format!("{}: {err}", t!("wardrobe.toast_cape_failed")),
                        );
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
}

async fn load_access_token(
    account_service: Option<Arc<tokio::sync::Mutex<silex_core::auth::AccountService>>>,
    record_id: Uuid,
) -> Option<String> {
    let service = account_service?;
    let guard = service.lock().await;
    let secrets = guard.load_secrets(record_id).ok().flatten()?;
    secrets
        .access_token
        .map(|token| token.expose_secret().to_string())
}
