//! 微软正版账号认证编排（Device Code / Auth Code PKCE / 启动前静默续期）。
//!
//! 严格遵循 OAuth 2.0 Public Client 规范：`silex-core` 绝不硬编码任何 Azure `client_id`，
//! 必须由上层调用方通过 [`MicrosoftAuthConfig`] 显式注入。

use std::time::Duration;

use mc_authkit::jiff::{SignedDuration, Timestamp};
use mc_authkit::microsoft::{
    DeviceCodePrompt, LoopbackServer, MicrosoftAuth, MicrosoftAuthConfig, MicrosoftAuthStep,
};
use mc_authkit::{MicrosoftAccount, Profile, Skin};
use uuid::Uuid;

use super::AccountService;
use crate::auth::model::{AccountKind, AccountSummary, StoredSecrets};
use crate::error::{CoreError, Result, VaultErrorKind};

/// 启动前静默续期的默认提前量（令牌剩余有效期不足 5 分钟即触发续期）。
pub const DEFAULT_TOKEN_REFRESH_LEEWAY: Duration = Duration::from_secs(300);

impl AccountService {
    /// 执行微软正版 Device Code Flow 登录并入库。
    ///
    /// - `on_prompt` 在拿到 `user_code` 与 `verification_uri` 后立即回调，供 CLI / UI 展示；
    /// - `on_progress` 在各阶段切换时回调；
    /// - 认证成功后自动按 `profile_uuid` 去重更新已有微软记录或创建新记录。
    pub async fn login_microsoft_device_code(
        &mut self,
        client: reqwest::Client,
        config: MicrosoftAuthConfig,
        set_active: bool,
        mut on_prompt: impl FnMut(&DeviceCodePrompt),
        mut on_progress: impl FnMut(MicrosoftAuthStep),
    ) -> Result<AccountSummary> {
        validate_microsoft_client_id(&config)?;
        let auth = MicrosoftAuth::new(client, config);
        let prompt = auth.request_device_code().await?;
        on_prompt(&prompt);

        on_progress(MicrosoftAuthStep::ExchangingOAuthToken);
        let oauth_token = auth.poll_device_code(&prompt).await?;
        let ms_account = auth
            .complete_with_oauth_token(&oauth_token, on_progress)
            .await?;

        self.save_microsoft_account(ms_account, set_active).await
    }
}

/// 微软正版 PKCE 回环回调登录配置。
#[derive(Debug, Clone, Copy)]
pub struct MicrosoftPkceLoopbackOptions<'a> {
    /// 本地监听端口（传 `0` 表示由操作系统分配临时空闲端口）。
    pub callback_port: u16,
    /// 回环回调路径（如 `"/callback"`）。
    pub callback_path: &'a str,
    /// 等待浏览器授权回调的超时时长。
    pub timeout: Duration,
    /// 登录入库后是否立即切换为当前活跃账号。
    pub set_active: bool,
}

impl AccountService {
    /// 执行微软正版 Authorization Code + PKCE（本地 `127.0.0.1` 回环回调）登录并入库。
    ///
    /// - `on_authorize_url` 在监听就绪后回调完整浏览器授权 URL；
    /// - 收到回调后自动完成 CSRF `state` 校验、令牌交换与四跳认证链。
    pub async fn login_microsoft_pkce_loopback(
        &mut self,
        client: reqwest::Client,
        config: MicrosoftAuthConfig,
        options: MicrosoftPkceLoopbackOptions<'_>,
        mut on_authorize_url: impl FnMut(&str),
        mut on_progress: impl FnMut(MicrosoftAuthStep),
    ) -> Result<AccountSummary> {
        validate_microsoft_client_id(&config)?;
        let auth = MicrosoftAuth::new(client, config);
        let server = LoopbackServer::bind(options.callback_port, options.callback_path).await?;
        let challenge = auth.build_auth_code_challenge_with_redirect_uri(&server.redirect_uri())?;
        on_authorize_url(&challenge.authorize_url);

        let callback = server.wait_for_callback(options.timeout).await?;
        on_progress(MicrosoftAuthStep::ExchangingOAuthToken);
        let oauth_token = auth
            .exchange_auth_code(&challenge, callback.code.expose_secret(), &callback.state)
            .await?;
        let ms_account = auth
            .complete_with_oauth_token(&oauth_token, on_progress)
            .await?;

        self.save_microsoft_account(ms_account, options.set_active)
            .await
    }

    /// 判断给定微软账号摘要的访问令牌是否已过期或即将在 `leeway` 内过期。
    #[must_use]
    pub fn microsoft_token_needs_refresh(summary: &AccountSummary, leeway: Duration) -> bool {
        Self::microsoft_token_needs_refresh_at(summary, Timestamp::now(), leeway)
    }

    /// 在指定基准时间 `now` 下判定微软访问令牌是否需要静默续期。
    #[must_use]
    pub(crate) fn microsoft_token_needs_refresh_at(
        summary: &AccountSummary,
        now: Timestamp,
        leeway: Duration,
    ) -> bool {
        let Some(expires_at_sec) = summary.token_expires_at else {
            return true;
        };
        let Ok(expires_at) = Timestamp::from_second(expires_at_sec) else {
            return true;
        };
        let Ok(signed_leeway) = SignedDuration::try_from(leeway) else {
            return true;
        };
        let Ok(cutoff) = now.checked_add(signed_leeway) else {
            return true;
        };
        cutoff >= expires_at
    }

    /// 启动前检查指定微软账号的令牌有效期；若即将过期或已过期，则使用 `refresh_token` 静默续期并回写凭据库。
    ///
    /// 若令牌仍在有效期内且距离过期超过 `leeway`，直接返回当前账号摘要，不发起任何网络请求。
    pub async fn ensure_microsoft_session_fresh(
        &mut self,
        record_id: Uuid,
        client: reqwest::Client,
        config: MicrosoftAuthConfig,
        leeway: Duration,
        on_progress: impl FnMut(MicrosoftAuthStep),
    ) -> Result<AccountSummary> {
        let ctx = self.load_microsoft_refresh_context(record_id).await?;
        if !Self::microsoft_token_needs_refresh(&ctx.summary, leeway) {
            return Ok(ctx.summary);
        }
        self.refresh_microsoft_account_with_context(ctx, client, config, on_progress)
            .await
    }

    /// 忽略本地过期时间，强制使用 `refresh_token` 刷新指定微软账号会话并回写凭据库。
    ///
    /// 适用于远端接口返回 `401 Unauthorized`（如本地时钟偏移或令牌被远端提前吊销）后的单次重试。
    pub async fn force_refresh_microsoft_session(
        &mut self,
        record_id: Uuid,
        client: reqwest::Client,
        config: MicrosoftAuthConfig,
        on_progress: impl FnMut(MicrosoftAuthStep),
    ) -> Result<AccountSummary> {
        let ctx = self.load_microsoft_refresh_context(record_id).await?;
        self.refresh_microsoft_account_with_context(ctx, client, config, on_progress)
            .await
    }

    /// 读取微软账号摘要与当前凭据，校验账号类型与访问令牌存在性。
    async fn load_microsoft_refresh_context(
        &self,
        record_id: Uuid,
    ) -> Result<MicrosoftRefreshContext> {
        let Some(summary) = self.get_account_async(record_id).await? else {
            return Err(CoreError::InvalidConfig {
                detail: format!("account record '{record_id}' not found"),
            });
        };
        if !matches!(summary.kind, AccountKind::Microsoft) {
            return Err(CoreError::InvalidConfig {
                detail: format!("account record '{record_id}' is not a Microsoft account"),
            });
        }

        let mut secrets =
            self.load_secrets_async(record_id)
                .await?
                .ok_or_else(|| CoreError::Vault {
                    kind: VaultErrorKind::Read,
                    detail: format!("missing credentials for Microsoft account '{record_id}'"),
                })?;
        let access_token = secrets
            .access_token
            .take()
            .ok_or_else(|| CoreError::Vault {
                kind: VaultErrorKind::Read,
                detail: format!("missing access token for Microsoft account '{record_id}'"),
            })?;
        Ok(MicrosoftRefreshContext {
            summary,
            access_token,
            refresh_token: secrets.refresh_token,
        })
    }

    /// 使用已加载的微软账号上下文执行刷新并原子回写索引与凭据库。
    async fn refresh_microsoft_account_with_context(
        &mut self,
        ctx: MicrosoftRefreshContext,
        client: reqwest::Client,
        config: MicrosoftAuthConfig,
        on_progress: impl FnMut(MicrosoftAuthStep),
    ) -> Result<AccountSummary> {
        validate_microsoft_client_id(&config)?;
        let record_id = ctx.summary.record_id;
        let expires_at = ctx
            .summary
            .token_expires_at
            .and_then(|sec| Timestamp::from_second(sec).ok())
            .unwrap_or(Timestamp::UNIX_EPOCH);

        let existing = MicrosoftAccount {
            profile: Profile {
                id: ctx.summary.profile_uuid,
                name: ctx.summary.username,
                skin: ctx.summary.skin_url.map(|url| Skin {
                    id: None,
                    url,
                    variant: None,
                }),
            },
            access_token: ctx.access_token,
            refresh_token: ctx.refresh_token,
            expires_at,
            xuid: None,
        };

        let auth = MicrosoftAuth::new(client, config);
        let refreshed = auth.refresh_account(&existing, on_progress).await?;
        self.save_microsoft_account_with_id(record_id, refreshed, false)
            .await
    }

    /// 将 `mc-authkit` 返回的微软账号按 `profile_uuid` 去重写入索引与凭据库。
    async fn save_microsoft_account(
        &mut self,
        account: MicrosoftAccount,
        set_active: bool,
    ) -> Result<AccountSummary> {
        let index = self.load_index_async().await?.index;
        let record_id = index
            .accounts
            .iter()
            .find(|item| {
                matches!(item.kind, AccountKind::Microsoft)
                    && item.profile_uuid == account.profile.id
            })
            .map_or_else(Uuid::new_v4, |item| item.record_id);

        self.save_microsoft_account_with_id(record_id, account, set_active)
            .await
    }

    /// 使用指定 `record_id` 写入微软账号的非敏感摘要与敏感令牌。
    async fn save_microsoft_account_with_id(
        &mut self,
        record_id: Uuid,
        account: MicrosoftAccount,
        set_active: bool,
    ) -> Result<AccountSummary> {
        let summary = AccountSummary {
            record_id,
            username: account.profile.name,
            profile_uuid: account.profile.id,
            kind: AccountKind::Microsoft,
            skin_url: account.profile.skin.map(|skin| skin.url),
            token_expires_at: Some(account.expires_at.as_second()),
            offline_skin_id: None,
            offline_skin_variant: None,
        };
        let secrets = StoredSecrets {
            access_token: Some(account.access_token),
            refresh_token: account.refresh_token,
            client_token: None,
        };
        self.upsert_account_async(summary, Some(secrets), set_active)
            .await
    }
}

/// 微软账号刷新流程所需的非敏感摘要与敏感令牌上下文。
struct MicrosoftRefreshContext {
    summary: AccountSummary,
    access_token: mc_authkit::SecretToken,
    refresh_token: Option<mc_authkit::SecretToken>,
}

/// 校验调用方显式注入了非空的 Azure Public `client_id`。
fn validate_microsoft_client_id(config: &MicrosoftAuthConfig) -> Result<()> {
    if config.client_id.trim().is_empty() {
        return Err(CoreError::InvalidConfig {
            detail: "MicrosoftAuthConfig::client_id must not be empty".to_owned(),
        });
    }
    Ok(())
}
