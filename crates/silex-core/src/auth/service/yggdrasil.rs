//! Yggdrasil / authlib-injector（ALI）外置登录编排。
//!
//! 封装 `mc-authkit::yggdrasil` 的 ALI 元数据探测、密码登录、两步式多角色选择
//! 以及启动前 `validate` / `refresh` 会话校验与静默续期。

use mc_authkit::yggdrasil::{
    AliServerMetadata, PendingProfileSelection, YggdrasilAuthOutcome, YggdrasilClient,
};
use mc_authkit::{Profile, SecretToken, Skin, YggdrasilAccount};
use uuid::Uuid;

use super::AccountService;
use crate::auth::model::{AccountKind, AccountSummary, StoredSecrets};
use crate::error::{CoreError, Result};

/// Yggdrasil 登录编排结果。
///
/// 当外置认证服务器存在多个游戏角色且未自动绑定时，返回 [`Self::NeedsProfileSelection`]，
/// 由上层 CLI / UI 展示角色列表并调用 [`AccountService::complete_yggdrasil_profile_selection`] 完成入库。
#[derive(Debug, Clone)]
pub enum YggdrasilLoginOutcome {
    /// 已绑定角色并完成索引与凭据库入库。
    Authenticated(AccountSummary),
    /// 认证成功但尚未绑定角色，需要用户从候选角色中选择。
    NeedsProfileSelection(PendingYggdrasilSelection),
}

/// 待完成角色选择的 Yggdrasil 中间会话句柄。
#[derive(Debug, Clone)]
pub struct PendingYggdrasilSelection {
    /// 底层 `mc-authkit` 待选会话（令牌字段受 `SecretToken` 脱敏保护）。
    pub(crate) pending: PendingProfileSelection,
    /// ALI 探测得到的服务器元信息。
    pub metadata: AliServerMetadata,
}

impl PendingYggdrasilSelection {
    /// 返回规范化后的 Yggdrasil API 根地址。
    #[must_use]
    pub fn api_url(&self) -> &str {
        &self.pending.api_url
    }

    /// 返回当前账号可选的游戏角色列表。
    #[must_use]
    pub fn available_profiles(&self) -> &[Profile] {
        &self.pending.available_profiles
    }

    /// 返回 ALI 探测获取的 `prefetched` Base64 元数据原文。
    #[must_use]
    pub fn prefetched_base64(&self) -> Option<&str> {
        self.pending.prefetched_metadata.as_deref()
    }
}

impl AccountService {
    /// 通过 authlib-injector（ALI）规范探测指定认证服务器元数据。
    ///
    /// 返回规范化 API 根地址、原始 JSON 与用于 `-Dauthlibinjector.yggdrasil.prefetched` 的 Base64 原文。
    pub async fn discover_yggdrasil_server(
        client: &reqwest::Client,
        server_url: &str,
    ) -> Result<AliServerMetadata> {
        let (_yggdrasil, metadata) = YggdrasilClient::discover(client.clone(), server_url).await?;
        Ok(metadata)
    }

    /// 执行 Yggdrasil / ALI 外置登录（自动执行 ALI 元数据探测与密码认证）。
    ///
    /// - 若服务器自动绑定角色，则直接将令牌写入凭据库、非敏感索引写入存储并返回 [`YggdrasilLoginOutcome::Authenticated`]；
    /// - 若账号拥有多个未绑定角色，则返回 [`YggdrasilLoginOutcome::NeedsProfileSelection`] 供调用方二次选择。
    pub async fn login_yggdrasil(
        &mut self,
        client: reqwest::Client,
        server_url: &str,
        username: &str,
        password: &str,
        set_active: bool,
    ) -> Result<YggdrasilLoginOutcome> {
        let (yggdrasil, metadata) = YggdrasilClient::discover(client, server_url).await?;
        match yggdrasil.authenticate(username, password, None).await? {
            YggdrasilAuthOutcome::Authenticated(account) => {
                let summary = self.save_yggdrasil_account(&account, set_active).await?;
                Ok(YggdrasilLoginOutcome::Authenticated(summary))
            }
            YggdrasilAuthOutcome::NeedsProfileSelection(pending) => {
                Ok(YggdrasilLoginOutcome::NeedsProfileSelection(
                    PendingYggdrasilSelection { pending, metadata },
                ))
            }
        }
    }

    /// 完成 Yggdrasil 两步式多角色选择并入库。
    pub async fn complete_yggdrasil_profile_selection(
        &mut self,
        client: &reqwest::Client,
        selection: PendingYggdrasilSelection,
        profile_id: Uuid,
        set_active: bool,
    ) -> Result<AccountSummary> {
        let account = selection.pending.select_profile(client, profile_id).await?;
        self.save_yggdrasil_account(&account, set_active).await
    }

    /// 启动前校验指定 Yggdrasil 账号的会话令牌有效性；若已失效则自动调用 `/authserver/refresh` 续期并回写凭据库。
    ///
    /// - 先调用 `POST /authserver/validate`：有效时直接返回原账号摘要，避免无谓轮换令牌；
    /// - 当服务器返回 HTTP 403 指示失效时，调用 `POST /authserver/refresh`（不携带 `selectedProfile`）换取新令牌并持久化。
    pub async fn ensure_yggdrasil_session_fresh(
        &mut self,
        record_id: Uuid,
        client: reqwest::Client,
    ) -> Result<AccountSummary> {
        let Some(summary) = self.get_account_async(record_id).await? else {
            return Err(CoreError::InvalidConfig {
                detail: format!("account record '{record_id}' not found"),
            });
        };
        let (api_root, prefetched_base64) = match &summary.kind {
            AccountKind::Yggdrasil {
                api_root,
                prefetched_base64,
            } => (api_root.clone(), prefetched_base64.clone()),
            _ => {
                return Err(CoreError::InvalidConfig {
                    detail: format!("account record '{record_id}' is not a Yggdrasil account"),
                });
            }
        };

        let secrets =
            self.load_secrets_async(record_id)
                .await?
                .ok_or_else(|| CoreError::Vault {
                    detail: format!("missing credentials for Yggdrasil account '{record_id}'"),
                })?;
        let access_token = secrets.access_token.ok_or_else(|| CoreError::Vault {
            detail: format!("missing access token for Yggdrasil account '{record_id}'"),
        })?;
        let client_token = secrets.client_token.ok_or_else(|| CoreError::Vault {
            detail: format!("missing client token for Yggdrasil account '{record_id}'"),
        })?;

        let mut yggdrasil = YggdrasilClient::new(client, api_root.clone());
        if let Some(ref prefetched) = prefetched_base64 {
            yggdrasil = yggdrasil.with_prefetched_metadata(prefetched.clone());
        }

        if yggdrasil
            .validate(&access_token, Some(client_token.expose_secret()))
            .await?
        {
            return Ok(summary);
        }

        let existing = YggdrasilAccount {
            api_url: api_root,
            profile: Profile {
                id: summary.profile_uuid,
                name: summary.username.clone(),
                skin: summary.skin_url.clone().map(|url| Skin {
                    id: None,
                    url,
                    variant: None,
                }),
            },
            access_token,
            client_token: client_token.expose_secret().to_owned(),
            prefetched_metadata: prefetched_base64,
        };

        let mut refreshed = yggdrasil.refresh(&existing).await?;
        // 外置登录刷新响应通常不回传材质信息，缺失时保留既有皮肤 URL。
        if refreshed.profile.skin.is_none() {
            refreshed.profile.skin = existing.profile.skin;
        }
        self.save_yggdrasil_account_with_id(record_id, &refreshed, false)
            .await
    }

    /// 将 `mc-authkit` 返回的 Yggdrasil 账号按 `(api_root, profile_uuid)` 去重写入索引与凭据库。
    async fn save_yggdrasil_account(
        &mut self,
        account: &YggdrasilAccount,
        set_active: bool,
    ) -> Result<AccountSummary> {
        let index = self.load_index_async().await?.index;
        let record_id = index
            .accounts
            .iter()
            .find(|item| {
                matches!(
                    &item.kind,
                    AccountKind::Yggdrasil { api_root, .. } if api_root == &account.api_url
                ) && item.profile_uuid == account.profile.id
            })
            .map_or_else(Uuid::new_v4, |item| item.record_id);

        self.save_yggdrasil_account_with_id(record_id, account, set_active)
            .await
    }

    /// 使用指定 `record_id` 写入 Yggdrasil 账号的非敏感摘要与敏感令牌。
    async fn save_yggdrasil_account_with_id(
        &mut self,
        record_id: Uuid,
        account: &YggdrasilAccount,
        set_active: bool,
    ) -> Result<AccountSummary> {
        let summary = AccountSummary {
            record_id,
            username: account.profile.name.clone(),
            profile_uuid: account.profile.id,
            kind: AccountKind::Yggdrasil {
                api_root: account.api_url.clone(),
                prefetched_base64: account.prefetched_metadata.clone(),
            },
            skin_url: account.profile.skin.as_ref().map(|skin| skin.url.clone()),
            token_expires_at: None,
            offline_skin_id: None,
            offline_skin_variant: None,
        };
        let secrets = StoredSecrets {
            access_token: Some(account.access_token.clone()),
            refresh_token: None,
            client_token: Some(SecretToken::new(account.client_token.clone())),
        };
        self.upsert_account_async(summary, Some(secrets), set_active)
            .await
    }
}
