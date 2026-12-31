//! 3D 皮肤衣柜远端同步与离线绑定异步任务（封装 `TokioRuntime::spawn` 与在线账号解析）。

use std::sync::Arc;

use gpui_kit::{Context, Task};
use rust_i18n::t;
use silex_core::auth::{AccountKind, AccountService, AccountSummary};
use silex_core::skin::{
    RemoteCape, SavedSkin, SkinModelVariant, SkinStore, download_cape_texture,
    download_texture_bytes, fetch_remote_profile_skins, set_microsoft_active_cape,
    upload_skin_to_account,
};
use silex_skin::CapeTexture;
use tokio::sync::Mutex;
use tokio::task::JoinError;
use uuid::Uuid;

use super::WardrobePage;
use super::dock::active_account_summary;
use crate::app::{AppState, ToastKind};
use crate::features::accounts::actions::{self as account_actions, AccountSnapshot};
use crate::infra::runtime::TokioRuntime;

/// 后台 Tokio 任务返回句柄类型别名。
pub(super) type SpawnTask<T> = Option<Task<Result<Result<T, silex_core::CoreError>, JoinError>>>;

/// 在线账号上下文（正版 / 外置账号与 HTTP/账号服务句柄）。
pub(super) struct OnlineAccountContext {
    pub(super) account: AccountSummary,
    pub(super) http_client: reqwest::Client,
    pub(super) account_service: Option<Arc<Mutex<AccountService>>>,
}

/// 远端账号同步任务返回结果。
pub(super) struct RemoteSyncOutcome {
    pub(super) synced_skin_id: Option<Uuid>,
    pub(super) skin_variant: SkinModelVariant,
    pub(super) uploadable_skin: bool,
    pub(super) reloaded_skins: Option<Vec<SavedSkin>>,
    pub(super) capes: Vec<RemoteCape>,
    pub(super) active_cape_id: Option<String>,
    pub(super) cape_texture: Option<CapeTexture>,
}

/// 解析当前活跃的在线账号（Microsoft 正版或 Yggdrasil 外置）。
pub(super) fn resolve_online_account(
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
        http_client: app.http_client(),
        account_service: app.account_service.as_ref().map(Arc::clone),
    })
}

/// 派发拉取正版/外置账号远端皮肤与披风的后台任务。
pub(super) fn spawn_sync_account_task(
    account: AccountSummary,
    store: SkinStore,
    http_client: reqwest::Client,
    account_service: Option<Arc<Mutex<AccountService>>>,
    cx: &mut Context<WardrobePage>,
) -> SpawnTask<RemoteSyncOutcome> {
    let record_id = account.record_id;
    let username = account.username;
    let kind = account.kind;
    let profile_uuid = account.profile_uuid;

    TokioRuntime::spawn(cx, async move {
        let access_token = load_access_token(account_service, record_id).await;
        let profile =
            fetch_remote_profile_skins(&http_client, &kind, profile_uuid, access_token.as_deref())
                .await?;

        let mut synced_skin_id: Option<Uuid> = None;
        if let Some(skin_url) = profile.skin_url.as_deref() {
            let png_bytes = download_texture_bytes(&http_client, skin_url).await?;
            let store_clone = store.clone();
            let variant = profile.skin_variant;
            let outcome = tokio::task::spawn_blocking(move || {
                store_clone.sync_account_skin_bytes(username, &png_bytes, variant)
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
        Ok(RemoteSyncOutcome {
            synced_skin_id,
            skin_variant: profile.skin_variant,
            uploadable_skin: profile.uploadable_skin,
            reloaded_skins,
            capes: profile.capes,
            active_cape_id: active_cape.and_then(|c| c.id),
            cape_texture,
        })
    })
}

/// 上传皮肤到在线账号的任务参数包。
pub(super) struct UploadSkinTaskParams {
    pub(super) account: AccountSummary,
    pub(super) skin: SavedSkin,
    pub(super) variant: SkinModelVariant,
    pub(super) store: SkinStore,
    pub(super) http_client: reqwest::Client,
    pub(super) account_service: Option<Arc<Mutex<AccountService>>>,
}

/// 派发上传皮肤到正版/外置账号的后台任务。
pub(super) fn spawn_upload_skin_task(
    params: UploadSkinTaskParams,
    cx: &mut Context<WardrobePage>,
) -> SpawnTask<()> {
    let UploadSkinTaskParams {
        account,
        skin,
        variant,
        store,
        http_client,
        account_service,
    } = params;
    let record_id = account.record_id;
    let kind = account.kind;
    let profile_uuid = account.profile_uuid;

    TokioRuntime::spawn(cx, async move {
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
    })
}

/// 派发更新离线账号绑定皮肤（`skin_id = None` 时清除绑定）的后台任务。
pub(super) fn spawn_set_offline_skin_task(
    service: Arc<Mutex<AccountService>>,
    record_id: Uuid,
    skin_id: Option<Uuid>,
    variant: Option<SkinModelVariant>,
    cx: &mut Context<WardrobePage>,
) -> SpawnTask<AccountSnapshot> {
    TokioRuntime::spawn(cx, async move {
        let mut svc = service.lock().await;
        svc.set_offline_skin(record_id, skin_id, variant)?;
        account_actions::snapshot_from_service(&svc)
    })
}

/// 派发切换或隐藏 Microsoft 正版账号激活披风的后台任务。
pub(super) fn spawn_select_cape_task(
    record_id: Uuid,
    cape_id: Option<String>,
    cape_url: Option<String>,
    http_client: reqwest::Client,
    account_service: Option<Arc<Mutex<AccountService>>>,
    cx: &mut Context<WardrobePage>,
) -> SpawnTask<Option<CapeTexture>> {
    TokioRuntime::spawn(cx, async move {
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
        Ok(cape_tex)
    })
}

/// 从账号安全存储加载当前账号的访问令牌。
async fn load_access_token(
    account_service: Option<Arc<Mutex<AccountService>>>,
    record_id: Uuid,
) -> Option<String> {
    let service = account_service?;
    let guard = service.lock().await;
    let secrets = guard.load_secrets(record_id).ok().flatten()?;
    secrets
        .access_token
        .map(|token| token.expose_secret().to_string())
}
