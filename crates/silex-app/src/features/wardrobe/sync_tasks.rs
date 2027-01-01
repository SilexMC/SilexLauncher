//! 3D 皮肤衣柜远端同步与离线绑定异步任务（封装 `TokioRuntime::spawn` 与在线账号解析）。

use std::sync::Arc;

use gpui_kit::{Context, Task};
use rust_i18n::t;
use silex_core::CoreError;
use silex_core::auth::mc_authkit::microsoft::MicrosoftAuthConfig;
use silex_core::auth::{AccountKind, AccountService, AccountSummary, DEFAULT_TOKEN_REFRESH_LEEWAY};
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
use crate::infra::config::resolve_microsoft_client_id;
use crate::infra::runtime::TokioRuntime;

/// 后台 Tokio 任务返回句柄类型别名。
pub(super) type SpawnTask<T> = Option<Task<Result<Result<T, CoreError>, JoinError>>>;

/// 在线账号上下文（正版 / 外置账号与 HTTP/账号服务句柄）。
pub(super) struct OnlineAccountContext {
    pub(super) account: AccountSummary,
    pub(super) http_client: reqwest::Client,
    pub(super) account_service: Option<Arc<Mutex<AccountService>>>,
}

/// 远端账号同步任务返回结果。
pub(super) struct RemoteSyncOutcome {
    pub(super) synced_skin_id: Option<Uuid>,
    pub(super) synced_skin_url: Option<String>,
    pub(super) synced_skin_png_bytes: Option<Vec<u8>>,
    pub(super) skin_variant: SkinModelVariant,
    pub(super) uploadable_skin: bool,
    pub(super) reloaded_skins: Option<Vec<SavedSkin>>,
    pub(super) capes: Vec<RemoteCape>,
    pub(super) active_cape_id: Option<String>,
    pub(super) cape_texture: Option<CapeTexture>,
    pub(super) account_snapshot: Option<AccountSnapshot>,
}

/// 在线皮肤上传任务返回结果（含最新远端 URL、已上传 PNG 字节与可能刷新的账号快照）。
pub(super) struct UploadSkinOutcome {
    pub(super) new_skin_url: Option<String>,
    pub(super) png_bytes: Vec<u8>,
    pub(super) account_snapshot: Option<AccountSnapshot>,
}

/// 切换或隐藏正版披风任务返回结果。
pub(super) struct SelectCapeOutcome {
    pub(super) cape_texture: Option<CapeTexture>,
    pub(super) account_snapshot: Option<AccountSnapshot>,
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

/// 派发拉取正版/外置账号远端皮肤与披风的后台任务（微软账号自动续期并在 401 时强制刷新重试一次）。
pub(super) fn spawn_sync_account_task(
    account: AccountSummary,
    store: SkinStore,
    http_client: reqwest::Client,
    account_service: Option<Arc<Mutex<AccountService>>>,
    cx: &mut Context<WardrobePage>,
) -> SpawnTask<RemoteSyncOutcome> {
    let client_id = resolve_microsoft_client_id();

    TokioRuntime::spawn(cx, async move {
        let record_id = account.record_id;
        let username = account.username.clone();
        let kind = account.kind.clone();
        let profile_uuid = account.profile_uuid;

        let (access_token, mut account_snapshot) =
            prepare_access_token(&account, &http_client, account_service.as_ref(), &client_id)
                .await?;

        let profile = match fetch_remote_profile_skins(
            &http_client,
            &kind,
            profile_uuid,
            access_token.as_deref(),
        )
        .await
        {
            Ok(profile) => profile,
            Err(err) if matches!(kind, AccountKind::Microsoft) && is_unauthorized_error(&err) => {
                let (refreshed_token, snapshot) = force_refresh_microsoft_token(
                    record_id,
                    &http_client,
                    account_service.as_ref(),
                    &client_id,
                )
                .await?;
                account_snapshot = Some(snapshot);
                fetch_remote_profile_skins(
                    &http_client,
                    &kind,
                    profile_uuid,
                    Some(refreshed_token.as_str()),
                )
                .await?
            }
            Err(err) => return Err(err),
        };

        let mut synced_skin_id: Option<Uuid> = None;
        let mut synced_skin_png_bytes: Option<Vec<u8>> = None;
        let synced_skin_url = profile.skin_url.clone();

        if let Some(skin_url) = synced_skin_url.as_deref() {
            let png_bytes = download_texture_bytes(&http_client, skin_url).await?;
            let store_clone = store.clone();
            let variant = profile.skin_variant;
            let (outcome, png_bytes) = tokio::task::spawn_blocking(move || {
                let outcome = store_clone.sync_account_skin_bytes(username, &png_bytes, variant)?;
                Ok::<_, CoreError>((outcome, png_bytes))
            })
            .await
            .map_err(|err| CoreError::InvalidMetadata {
                detail: err.to_string(),
            })??;
            synced_skin_id = Some(outcome.skin.id);
            synced_skin_png_bytes = Some(png_bytes);
        }

        if synced_skin_url.is_some()
            && synced_skin_url != account.skin_url
            && let Some(service) = account_service.as_ref()
        {
            let mut svc = service.lock().await;
            if let Err(err) = svc
                .update_account_skin_url_async(record_id, synced_skin_url.clone())
                .await
            {
                tracing::warn!(
                    %err,
                    account_id = %record_id,
                    "同步远端皮肤后持久化账号 skin_url 失败"
                );
            } else if let Ok(snapshot) = account_actions::snapshot_from_service(&svc) {
                account_snapshot = Some(snapshot);
            }
        }

        let active_cape = profile.active_cape().cloned();
        let cape_texture = if let Some(cape) = active_cape.as_ref() {
            download_cape_texture(&http_client, &cape.url).await.ok()
        } else {
            None
        };

        let reloaded_skins = tokio::task::spawn_blocking(move || store.load_skins())
            .await
            .ok()
            .and_then(Result::ok);
        Ok(RemoteSyncOutcome {
            synced_skin_id,
            synced_skin_url,
            synced_skin_png_bytes,
            skin_variant: profile.skin_variant,
            uploadable_skin: profile.uploadable_skin,
            reloaded_skins,
            capes: profile.capes,
            active_cape_id: active_cape.and_then(|c| c.id),
            cape_texture,
            account_snapshot,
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

/// 派发上传皮肤到正版/外置账号的后台任务（微软账号自动续期并在 401 时强制刷新重试一次，成功后持久化最新 `skin_url`）。
pub(super) fn spawn_upload_skin_task(
    params: UploadSkinTaskParams,
    cx: &mut Context<WardrobePage>,
) -> SpawnTask<UploadSkinOutcome> {
    let UploadSkinTaskParams {
        account,
        skin,
        variant,
        store,
        http_client,
        account_service,
    } = params;
    let client_id = resolve_microsoft_client_id();

    TokioRuntime::spawn(cx, async move {
        let record_id = account.record_id;
        let kind = account.kind.clone();
        let profile_uuid = account.profile_uuid;

        let png_bytes = tokio::task::spawn_blocking(move || store.read_skin_png_bytes(&skin))
            .await
            .map_err(|err| CoreError::InvalidMetadata {
                detail: err.to_string(),
            })??;

        let (token_opt, mut account_snapshot) =
            prepare_access_token(&account, &http_client, account_service.as_ref(), &client_id)
                .await?;
        let token =
            token_opt
                .filter(|t| !t.trim().is_empty())
                .ok_or_else(|| CoreError::InvalidConfig {
                    detail: "missing access token, please refresh account".to_string(),
                })?;

        let (mut new_skin_url, active_token) = match upload_skin_to_account(
            &http_client,
            &kind,
            profile_uuid,
            &token,
            png_bytes.clone(),
            variant,
        )
        .await
        {
            Ok(url) => (url, token),
            Err(err) if matches!(kind, AccountKind::Microsoft) && is_unauthorized_error(&err) => {
                let (refreshed_token, snapshot) = force_refresh_microsoft_token(
                    record_id,
                    &http_client,
                    account_service.as_ref(),
                    &client_id,
                )
                .await?;
                account_snapshot = Some(snapshot);
                let url = upload_skin_to_account(
                    &http_client,
                    &kind,
                    profile_uuid,
                    &refreshed_token,
                    png_bytes.clone(),
                    variant,
                )
                .await?;
                (url, refreshed_token)
            }
            Err(err) => return Err(err),
        };

        if new_skin_url.is_none() {
            match fetch_remote_profile_skins(
                &http_client,
                &kind,
                profile_uuid,
                Some(active_token.as_str()),
            )
            .await
            {
                Ok(profile) => {
                    new_skin_url = profile.skin_url;
                }
                Err(err) => {
                    tracing::debug!(
                        %err,
                        account_id = %record_id,
                        "上传皮肤后回查远端皮肤档案失败，跳过 skin_url 回填"
                    );
                }
            }
        }

        // 正版拿到新 URL 时立刻持久化；外置账号若未返回新 URL 则清空旧 URL 以便下次重新查询 profile
        let persist_skin_url = match &kind {
            AccountKind::Microsoft => new_skin_url.clone().map(Some),
            AccountKind::Yggdrasil { .. } => Some(new_skin_url.clone()),
            AccountKind::Offline => None,
        };
        if let (Some(service), Some(skin_url_update)) = (account_service.as_ref(), persist_skin_url)
        {
            let mut svc = service.lock().await;
            if let Err(err) = svc
                .update_account_skin_url_async(record_id, skin_url_update)
                .await
            {
                tracing::warn!(
                    %err,
                    account_id = %record_id,
                    "failed to persist updated account skin_url after upload"
                );
            } else if let Ok(snapshot) = account_actions::snapshot_from_service(&svc) {
                account_snapshot = Some(snapshot);
            }
        }

        Ok(UploadSkinOutcome {
            new_skin_url,
            png_bytes,
            account_snapshot,
        })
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
        svc.set_offline_skin_async(record_id, skin_id, variant)
            .await?;
        account_actions::snapshot_from_service(&svc)
    })
}

/// 切换或隐藏正版账号激活披风的任务参数包。
pub(super) struct SelectCapeTaskParams {
    pub(super) account: AccountSummary,
    pub(super) cape_id: Option<String>,
    pub(super) cape_url: Option<String>,
    pub(super) http_client: reqwest::Client,
    pub(super) account_service: Option<Arc<Mutex<AccountService>>>,
}

/// 派发切换或隐藏 Microsoft 正版账号激活披风的后台任务（自动续期并在 401 时强制刷新重试一次）。
pub(super) fn spawn_select_cape_task(
    params: SelectCapeTaskParams,
    cx: &mut Context<WardrobePage>,
) -> SpawnTask<SelectCapeOutcome> {
    let SelectCapeTaskParams {
        account,
        cape_id,
        cape_url,
        http_client,
        account_service,
    } = params;
    let client_id = resolve_microsoft_client_id();

    TokioRuntime::spawn(cx, async move {
        let record_id = account.record_id;
        let (token_opt, mut account_snapshot) =
            prepare_access_token(&account, &http_client, account_service.as_ref(), &client_id)
                .await?;
        let token =
            token_opt
                .filter(|t| !t.trim().is_empty())
                .ok_or_else(|| CoreError::InvalidConfig {
                    detail: "missing access token".to_string(),
                })?;

        match set_microsoft_active_cape(&http_client, &token, cape_id.as_deref()).await {
            Ok(()) => {}
            Err(err) if is_unauthorized_error(&err) => {
                let (refreshed_token, snapshot) = force_refresh_microsoft_token(
                    record_id,
                    &http_client,
                    account_service.as_ref(),
                    &client_id,
                )
                .await?;
                account_snapshot = Some(snapshot);
                set_microsoft_active_cape(&http_client, &refreshed_token, cape_id.as_deref())
                    .await?;
            }
            Err(err) => return Err(err),
        }

        let cape_texture = if let Some(url) = cape_url.as_deref() {
            download_cape_texture(&http_client, url).await.ok()
        } else {
            None
        };
        Ok(SelectCapeOutcome {
            cape_texture,
            account_snapshot,
        })
    })
}

/// 请求前准备在线账号的访问令牌：若微软正版令牌即将过期或已过期，则自动静默续期并生成新账号快照。
async fn prepare_access_token(
    account: &AccountSummary,
    http_client: &reqwest::Client,
    account_service: Option<&Arc<Mutex<AccountService>>>,
    client_id: &str,
) -> silex_core::Result<(Option<String>, Option<AccountSnapshot>)> {
    let Some(service) = account_service else {
        return Ok((None, None));
    };

    let mut svc = service.lock().await;
    let mut refreshed_snapshot = None;

    if matches!(account.kind, AccountKind::Microsoft)
        && AccountService::microsoft_token_needs_refresh(account, DEFAULT_TOKEN_REFRESH_LEEWAY)
    {
        svc.ensure_microsoft_session_fresh(
            account.record_id,
            http_client.clone(),
            MicrosoftAuthConfig::new(client_id.to_owned()),
            DEFAULT_TOKEN_REFRESH_LEEWAY,
            |_| {},
        )
        .await?;
        refreshed_snapshot = Some(account_actions::snapshot_from_service(&svc)?);
    }

    let token = read_access_token_from_service(&svc, account.record_id).await;
    Ok((token, refreshed_snapshot))
}

/// 收到 `401 Unauthorized` 时强制刷新一次微软账号令牌，返回最新访问令牌与账号快照。
async fn force_refresh_microsoft_token(
    record_id: Uuid,
    http_client: &reqwest::Client,
    account_service: Option<&Arc<Mutex<AccountService>>>,
    client_id: &str,
) -> silex_core::Result<(String, AccountSnapshot)> {
    let service = account_service.ok_or_else(|| CoreError::InvalidConfig {
        detail: "account service unavailable for token refresh".to_string(),
    })?;

    let mut svc = service.lock().await;
    svc.force_refresh_microsoft_session(
        record_id,
        http_client.clone(),
        MicrosoftAuthConfig::new(client_id.to_owned()),
        |_| {},
    )
    .await?;
    let snapshot = account_actions::snapshot_from_service(&svc)?;
    let token = read_access_token_from_service(&svc, record_id)
        .await
        .filter(|t| !t.trim().is_empty())
        .ok_or_else(|| CoreError::InvalidConfig {
            detail: "missing refreshed access token".to_string(),
        })?;
    Ok((token, snapshot))
}

/// 判断远端接口错误是否为 `HTTP 401 Unauthorized`。
fn is_unauthorized_error(err: &CoreError) -> bool {
    matches!(
        err,
        CoreError::Mirror { detail, .. } if detail.starts_with("HTTP 401")
    )
}

/// 从已加锁的账号服务中非阻塞读取指定账号的访问令牌明文。
async fn read_access_token_from_service(svc: &AccountService, record_id: Uuid) -> Option<String> {
    let secrets = svc.load_secrets_async(record_id).await.ok().flatten()?;
    secrets
        .access_token
        .map(|token| token.expose_secret().to_string())
}
