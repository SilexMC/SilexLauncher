//! 3D 皮肤衣柜与当前活跃账号（Microsoft 正版 / Yggdrasil 外置 / 离线）的皮肤与披风同步编排。

use gpui_kit::Context;
use rust_i18n::t;
use silex_core::auth::{AccountKind, AccountSummary};
use silex_core::skin::SkinModelVariant;
use uuid::Uuid;

use super::WardrobePage;
use super::dock::active_account_summary;
use super::sync_tasks::{self, SelectCapeTaskParams, UploadSkinTaskParams, resolve_online_account};
use crate::app::{AppState, ToastKind};
use crate::features::accounts::{AccountStoreGlobal, actions as account_actions, skin_cache};

impl WardrobePage {
    /// 判断异步回写任务是否仍与当前活跃账号及代际一致。
    fn is_sync_request_current(&self, req_account_id: Uuid, req_epoch: u64) -> bool {
        self.account_sync.sync_epoch == req_epoch
            && self.account_sync.synced_account_id == Some(req_account_id)
    }

    /// 当检测到当前活跃账号发生变化时，自动静默同步一次远端皮肤与披风，或恢复离线账号已绑定的本地皮肤。
    pub(super) fn sync_if_account_changed(&mut self, cx: &mut Context<Self>) {
        let current_id = active_account_summary(cx).map(|a| a.record_id);
        if self.account_sync.synced_account_id == current_id {
            return;
        }
        self.account_sync.sync_epoch = self.account_sync.sync_epoch.wrapping_add(1);
        self.account_sync.sync_task = None;
        self.account_sync.upload_task = None;
        self.account_sync.cape_task = None;
        self.account_sync.syncing = false;
        self.account_sync.uploading = false;
        self.account_sync.synced_account_id = current_id;
        self.account_sync.applied_skin_id = None;
        self.account_sync.applied_variant = None;
        self.account_sync.remote_upload_supported = None;
        self.account_sync.remote_capes.clear();
        self.account_sync.active_cape_id = None;
        self.armor.cape_menu_open = false;

        // 切号时立即关闭外观工作台并清空视口临时盔甲与披风（严禁持久化覆盖旧皮肤穿搭）
        self.close_armor_panel(cx);
        self.clear_transient_armor(cx);
        self.viewport.update(cx, |vp, cx| vp.set_cape(None, cx));

        if let Some(acc) = active_account_summary(cx) {
            if !matches!(acc.kind, AccountKind::Offline) {
                self.sync_active_account(false, cx);
            } else if let Some(bound_id) = acc.offline_skin_id
                && let Some(skin_variant) = self
                    .library
                    .skins
                    .iter()
                    .find(|s| s.id == bound_id)
                    .map(|s| s.variant)
            {
                let variant = acc.offline_skin_variant.unwrap_or(skin_variant);
                self.account_sync.applied_skin_id = Some(bound_id);
                self.account_sync.applied_variant = Some(variant);
                self.library.selected_id = Some(bound_id);
                self.apply_skin_to_viewport(bound_id, cx);
                self.viewport.update(cx, |vp, cx| {
                    vp.set_variant(silex_skin::SkinVariant::from(variant), cx);
                });
            }
        }
    }

    /// 从当前活跃的正版/外置账号拉取皮肤与披风，同步到本地衣柜与 3D 视口。
    pub(super) fn sync_active_account(&mut self, notify_user: bool, cx: &mut Context<Self>) {
        if self.account_sync.syncing {
            return;
        }
        let Some(ctx) = resolve_online_account(notify_user, cx) else {
            return;
        };
        let Some(store) = self.library.store.clone() else {
            return;
        };

        let req_account_id = ctx.account.record_id;
        let req_epoch = self.account_sync.sync_epoch.wrapping_add(1);
        self.account_sync.sync_epoch = req_epoch;
        self.account_sync.synced_account_id = Some(req_account_id);
        self.account_sync.syncing = true;
        cx.notify();

        let Some(bg_task) = sync_tasks::spawn_sync_account_task(
            ctx.account,
            store,
            ctx.http_client,
            ctx.account_service,
            cx,
        ) else {
            self.account_sync.syncing = false;
            cx.notify();
            return;
        };

        let ui_task = cx.spawn(async move |this, cx| {
            let result = bg_task.await;
            drop(this.update(cx, |page, cx| {
                if !page.is_sync_request_current(req_account_id, req_epoch) {
                    return;
                }
                page.account_sync.syncing = false;
                page.account_sync.sync_task = None;
                match result {
                    Ok(Ok(outcome)) => {
                        if let Some((list, active, mode)) = outcome.account_snapshot {
                            let accounts_entity = AccountStoreGlobal::entity(cx);
                            accounts_entity.update(cx, |state, cx| {
                                state.apply_snapshot(list, active, mode, cx);
                            });
                        }
                        if let Some(png_bytes) = outcome.synced_skin_png_bytes.as_deref()
                            && !skin_cache::apply_account_skin_bytes(
                                cx,
                                req_account_id,
                                png_bytes,
                                Some(outcome.synced_skin_url),
                            )
                        {
                            skin_cache::invalidate_account_skin(cx, req_account_id);
                            skin_cache::prefetch_account_skins(cx);
                        }
                        if let Some(list) = outcome.reloaded_skins {
                            page.library.skins = list;
                        }
                        page.account_sync.remote_capes = outcome.capes;
                        if page.account_sync.remote_capes.len() < 2 {
                            page.armor.cape_menu_open = false;
                        }
                        page.account_sync.active_cape_id = outcome.active_cape_id;
                        page.account_sync.applied_skin_id = outcome.synced_skin_id;
                        page.account_sync.applied_variant =
                            outcome.synced_skin_id.map(|_| outcome.skin_variant);
                        page.account_sync.remote_upload_supported = Some(outcome.uploadable_skin);

                        if let Some(tex) = outcome.cape_texture {
                            page.viewport.update(cx, |vp, cx| {
                                vp.set_cape(Some(tex), cx);
                                vp.set_cape_enabled(true, cx);
                            });
                        } else {
                            page.viewport.update(cx, |vp, cx| {
                                vp.set_cape(None, cx);
                            });
                        }

                        if let Some(id) = outcome.synced_skin_id {
                            page.library.selected_id = Some(id);
                            page.apply_skin_to_viewport(id, cx);
                        } else {
                            page.load_armor_for_selected_skin(cx);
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
                            let detail = account_actions::localize_auth_error(&err);
                            AppState::push_toast(
                                cx,
                                ToastKind::Error,
                                format!("{}: {detail}", t!("wardrobe.toast_sync_failed")),
                            );
                        }
                    }
                    Err(err) => {
                        tracing::warn!(
                            %err,
                            account_id = %req_account_id,
                            "wardrobe account sync background task aborted or cancelled"
                        );
                    }
                }
                cx.notify();
            }));
        });
        self.account_sync.sync_task = Some(ui_task);
    }

    /// 将当前衣柜正在预览的皮肤（含 Classic/Slim 变体）一键应用到当前活跃账号。
    pub(super) fn apply_selected_skin_to_account(&mut self, cx: &mut Context<Self>) {
        if self.account_sync.uploading {
            return;
        }
        let Some(selected_id) = self.library.selected_id else {
            return;
        };
        let variant = SkinModelVariant::from(self.viewport.read(cx).variant());

        if let Some(account) = active_account_summary(cx)
            && matches!(account.kind, AccountKind::Offline)
        {
            self.apply_selected_skin_to_offline_account(&account, selected_id, variant, cx);
            return;
        }

        let Some(ctx) = resolve_online_account(true, cx) else {
            return;
        };
        let Some(skin) = self
            .library
            .skins
            .iter()
            .find(|s| s.id == selected_id)
            .cloned()
        else {
            return;
        };
        let Some(store) = self.library.store.clone() else {
            return;
        };

        let record_id = ctx.account.record_id;
        let is_yggdrasil = matches!(ctx.account.kind, AccountKind::Yggdrasil { .. });
        let req_epoch = self.account_sync.sync_epoch;
        self.account_sync.uploading = true;
        cx.notify();

        let Some(bg_task) = sync_tasks::spawn_upload_skin_task(
            UploadSkinTaskParams {
                account: ctx.account,
                skin,
                variant,
                store,
                http_client: ctx.http_client,
                account_service: ctx.account_service,
            },
            cx,
        ) else {
            self.account_sync.uploading = false;
            cx.notify();
            return;
        };

        let ui_task = cx.spawn(async move |this, cx| {
            let result = bg_task.await;
            drop(this.update(cx, |page, cx| {
                if !page.is_sync_request_current(record_id, req_epoch) {
                    return;
                }
                page.account_sync.uploading = false;
                page.account_sync.upload_task = None;
                match result {
                    Ok(Ok(outcome)) => {
                        if let Some((list, active, mode)) = outcome.account_snapshot {
                            let accounts_entity = AccountStoreGlobal::entity(cx);
                            accounts_entity.update(cx, |state, cx| {
                                state.apply_snapshot(list, active, mode, cx);
                            });
                        }
                        page.account_sync.applied_skin_id = Some(selected_id);
                        page.account_sync.applied_variant = Some(variant);

                        let skin_url_override = if outcome.new_skin_url.is_some() {
                            Some(outcome.new_skin_url)
                        } else if is_yggdrasil {
                            Some(None)
                        } else {
                            None
                        };
                        if !skin_cache::apply_account_skin_bytes(
                            cx,
                            record_id,
                            &outcome.png_bytes,
                            skin_url_override,
                        ) {
                            skin_cache::invalidate_account_skin(cx, record_id);
                            skin_cache::prefetch_account_skins(cx);
                        }

                        AppState::push_toast(
                            cx,
                            ToastKind::Success,
                            t!("wardrobe.toast_apply_success").to_string(),
                        );
                    }
                    Ok(Err(silex_core::CoreError::SkinUploadUnsupported { .. })) => {
                        page.account_sync.remote_upload_supported = Some(false);
                        AppState::push_toast(
                            cx,
                            ToastKind::Warning,
                            t!("wardrobe.toast_apply_unsupported").to_string(),
                        );
                    }
                    Ok(Err(err)) => {
                        let detail = account_actions::localize_auth_error(&err);
                        AppState::push_toast(
                            cx,
                            ToastKind::Error,
                            format!("{}: {detail}", t!("wardrobe.toast_apply_failed")),
                        );
                    }
                    Err(err) => {
                        tracing::warn!(
                            %err,
                            account_id = %record_id,
                            "wardrobe online skin upload background task aborted or cancelled"
                        );
                    }
                }
                cx.notify();
            }));
        });
        self.account_sync.upload_task = Some(ui_task);
    }

    /// 将当前选中的本地皮肤绑定到离线账号，并持久化至账号索引与刷新头像缓存。
    fn apply_selected_skin_to_offline_account(
        &mut self,
        account: &AccountSummary,
        skin_id: Uuid,
        variant: SkinModelVariant,
        cx: &mut Context<Self>,
    ) {
        let Some((accounts_entity, service)) = account_actions::account_handles(cx) else {
            return;
        };
        let record_id = account.record_id;
        let req_epoch = self.account_sync.sync_epoch;
        self.account_sync.uploading = true;
        cx.notify();

        let Some(bg_task) = sync_tasks::spawn_set_offline_skin_task(
            service,
            record_id,
            Some(skin_id),
            Some(variant),
            cx,
        ) else {
            self.account_sync.uploading = false;
            cx.notify();
            return;
        };

        let ui_task = cx.spawn(async move |this, cx| {
            let result = bg_task.await;
            drop(this.update(cx, |page, cx| {
                if !page.is_sync_request_current(record_id, req_epoch) {
                    return;
                }
                page.account_sync.uploading = false;
                page.account_sync.upload_task = None;
                match result {
                    Ok(Ok((list, active, mode))) => {
                        accounts_entity.update(cx, |state, cx| {
                            state.apply_snapshot(list, active, mode, cx);
                        });
                        page.account_sync.applied_skin_id = Some(skin_id);
                        page.account_sync.applied_variant = Some(variant);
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
                    Err(err) => {
                        tracing::warn!(
                            %err,
                            account_id = %record_id,
                            "wardrobe offline skin bind background task aborted or cancelled"
                        );
                    }
                }
                cx.notify();
            }));
        });
        self.account_sync.upload_task = Some(ui_task);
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
        self.account_sync.applied_skin_id = None;
        self.account_sync.applied_variant = None;

        let Some((accounts_entity, service)) = account_actions::account_handles(cx) else {
            return;
        };
        let record_id = account.record_id;
        let Some(bg_task) =
            sync_tasks::spawn_set_offline_skin_task(service, record_id, None, None, cx)
        else {
            return;
        };

        cx.spawn(async move |_, cx| match bg_task.await {
            Ok(Ok((list, active, mode))) => {
                cx.update(|cx| {
                    accounts_entity.update(cx, |state, cx| {
                        state.apply_snapshot(list, active, mode, cx);
                    });
                    skin_cache::invalidate_account_skin(cx, record_id);
                });
            }
            Ok(Err(err)) => {
                tracing::warn!(
                    %err,
                    account_id = %record_id,
                    "failed to clear deleted offline skin binding"
                );
            }
            Err(err) => {
                tracing::warn!(
                    %err,
                    account_id = %record_id,
                    "clear offline skin binding background task aborted or cancelled"
                );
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
        if self.account_sync.cape_task.is_some() || self.account_sync.syncing {
            return;
        }
        self.armor.cape_menu_open = false;
        if self.account_sync.active_cape_id == cape_id {
            if cape_id.is_some() {
                self.viewport.update(cx, |vp, cx| {
                    vp.set_cape_enabled(true, cx);
                });
            }
            cx.notify();
            return;
        }
        let Some(ctx) = resolve_online_account(false, cx) else {
            return;
        };
        if !matches!(ctx.account.kind, AccountKind::Microsoft) {
            return;
        }
        let req_account_id = ctx.account.record_id;
        let req_epoch = self.account_sync.sync_epoch;
        let next_cape_id = cape_id.clone();

        let Some(bg_task) = sync_tasks::spawn_select_cape_task(
            SelectCapeTaskParams {
                account: ctx.account,
                cape_id,
                cape_url,
                http_client: ctx.http_client,
                account_service: ctx.account_service,
            },
            cx,
        ) else {
            return;
        };

        let ui_task = cx.spawn(async move |this, cx| {
            let result = bg_task.await;
            drop(this.update(cx, |page, cx| {
                if !page.is_sync_request_current(req_account_id, req_epoch) {
                    return;
                }
                page.account_sync.cape_task = None;
                match result {
                    Ok(Ok(outcome)) => {
                        if let Some((list, active, mode)) = outcome.account_snapshot {
                            let accounts_entity = AccountStoreGlobal::entity(cx);
                            accounts_entity.update(cx, |state, cx| {
                                state.apply_snapshot(list, active, mode, cx);
                            });
                        }
                        page.account_sync.active_cape_id = next_cape_id;
                        if let Some(tex) = outcome.cape_texture {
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
                        let detail = account_actions::localize_auth_error(&err);
                        AppState::push_toast(
                            cx,
                            ToastKind::Error,
                            format!("{}: {detail}", t!("wardrobe.toast_cape_failed")),
                        );
                    }
                    Err(err) => {
                        tracing::warn!(
                            %err,
                            account_id = %req_account_id,
                            "wardrobe cape selection background task aborted or cancelled"
                        );
                    }
                }
                cx.notify();
            }));
        });
        self.account_sync.cape_task = Some(ui_task);
        cx.notify();
    }
}
