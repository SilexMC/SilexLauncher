//! `AccountService` 离线与微软正版编排集成测试（基于 `wiremock` 与 `InMemoryVault`）。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use silex_core::auth::mc_authkit::SecretToken;
use silex_core::auth::mc_authkit::microsoft::{Endpoints, MicrosoftAuthConfig, MicrosoftAuthStep};
use silex_core::auth::{
    AccountKind, AccountService, AccountStore, AccountSummary, AccountsIndex, CredentialVault,
    InMemoryVault, StoredSecrets, VaultMode,
};
use silex_core::config::LauncherPaths;
use silex_core::{CoreError, Result};
use tokio::sync::oneshot;
use url::Url;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("silex-{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).map_err(|source| CoreError::Io {
            path: dir.clone(),
            source,
        })?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn mock_endpoints(base_url: &str) -> Endpoints {
    Endpoints {
        device_code_url: format!("{base_url}/devicecode"),
        authorize_url: format!("{base_url}/authorize"),
        token_url: format!("{base_url}/token"),
        xbl_auth_url: format!("{base_url}/xbl"),
        xsts_auth_url: format!("{base_url}/xsts"),
        minecraft_services_base_url: base_url.to_owned(),
    }
}

async fn mount_xbox_and_mc_chain(
    server: &MockServer,
    mc_access_token: &str,
    expires_in: u64,
    profile_name: &str,
) {
    Mock::given(method("POST"))
        .and(path("/xbl"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "Token": "xbl-token-demo",
            "DisplayClaims": { "xui": [{ "uhs": "uhs-123" }] }
        })))
        .mount(server)
        .await;

    Mock::given(method("POST"))
        .and(path("/xsts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "Token": "xsts-token-demo",
            "DisplayClaims": { "xui": [{ "uhs": "uhs-123", "xid": "2535412345" }] }
        })))
        .mount(server)
        .await;

    Mock::given(method("POST"))
        .and(path("/authentication/login_with_xbox"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": mc_access_token,
            "expires_in": expires_in
        })))
        .mount(server)
        .await;

    Mock::given(method("GET"))
        .and(path("/minecraft/profile"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "069a79f444e94726a5befca90e38aaf5",
            "name": profile_name,
            "skins": [{
                "id": "skin-1",
                "state": "ACTIVE",
                "url": "https://textures.minecraft.net/texture/demo-skin",
                "variant": "CLASSIC"
            }]
        })))
        .mount(server)
        .await;
}

#[tokio::test]
async fn microsoft_device_code_flow_stores_index_and_vault_separately() -> Result<()> {
    let server = MockServer::start().await;
    let base_url = server.uri();

    Mock::given(method("POST"))
        .and(path("/devicecode"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "user_code": "ABCD-EFGH",
            "device_code": "dev-code-123",
            "verification_uri": "https://microsoft.com/link",
            "expires_in": 900,
            "interval": 1,
            "message": "Enter code ABCD-EFGH"
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "token_type": "Bearer",
            "scope": "XboxLive.signin offline_access",
            "expires_in": 3600,
            "access_token": "ms-oauth-access-1",
            "refresh_token": "ms-oauth-refresh-1"
        })))
        .mount(&server)
        .await;

    mount_xbox_and_mc_chain(&server, "mc-jwt-access-1", 86_400, "SilexPlayer").await;

    let guard = TempDirGuard::new("ms-device-flow")?;
    let paths = LauncherPaths::from_root(guard.path());
    let vault = Arc::new(InMemoryVault::new());
    let mut service = AccountService::with_vault(
        AccountStore::from_paths(&paths),
        Arc::<InMemoryVault>::clone(&vault),
    );

    let client = reqwest::Client::default();
    let config =
        MicrosoftAuthConfig::new("test-public-client-id").with_endpoints(mock_endpoints(&base_url));

    let mut seen_code = None;
    let mut seen_steps = Vec::new();
    let summary = service
        .login_microsoft_device_code(
            client,
            config,
            true,
            |prompt| {
                seen_code = Some((prompt.user_code.clone(), prompt.verification_uri.clone()));
            },
            |step| seen_steps.push(step),
        )
        .await?;

    assert_eq!(
        seen_code,
        Some((
            "ABCD-EFGH".to_owned(),
            "https://microsoft.com/link".to_owned()
        ))
    );
    assert!(seen_steps.contains(&MicrosoftAuthStep::ExchangingOAuthToken));
    assert!(seen_steps.contains(&MicrosoftAuthStep::FetchingProfile));
    assert_eq!(summary.username, "SilexPlayer");
    assert_eq!(summary.kind, AccountKind::Microsoft);
    assert!(summary.token_expires_at.is_some());

    // 磁盘 accounts.toml 严禁出现任何敏感令牌
    let disk_toml = fs::read_to_string(paths.accounts_file()).map_err(|source| CoreError::Io {
        path: paths.accounts_file(),
        source,
    })?;
    assert!(!disk_toml.contains("mc-jwt-access-1"));
    assert!(!disk_toml.contains("ms-oauth-refresh-1"));

    // 凭据库完整保存 access_token 与 refresh_token
    let stored = service
        .load_secrets(summary.record_id)?
        .ok_or_else(|| CoreError::Vault {
            kind: silex_core::VaultErrorKind::Read,
            detail: "expected stored secrets".to_owned(),
        })?;
    assert_eq!(
        stored.access_token.as_ref().map(SecretToken::expose_secret),
        Some("mc-jwt-access-1")
    );
    assert_eq!(
        stored
            .refresh_token
            .as_ref()
            .map(SecretToken::expose_secret),
        Some("ms-oauth-refresh-1")
    );
    Ok(())
}

#[tokio::test]
async fn microsoft_pkce_loopback_and_silent_refresh_work_end_to_end() -> Result<()> {
    let server = MockServer::start().await;
    let base_url = server.uri();

    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "token_type": "Bearer",
            "scope": "XboxLive.signin offline_access",
            "expires_in": 3600,
            "access_token": "ms-oauth-pkce-access",
            "refresh_token": "ms-oauth-pkce-refresh-v1"
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;

    mount_xbox_and_mc_chain(&server, "mc-jwt-short-lived", 60, "PkcePlayer").await;

    let guard = TempDirGuard::new("ms-pkce-flow")?;
    let paths = LauncherPaths::from_root(guard.path());
    let mut service = AccountService::with_vault(
        AccountStore::from_paths(&paths),
        Arc::new(InMemoryVault::new()),
    );

    let client = reqwest::Client::default();
    let config =
        MicrosoftAuthConfig::new("test-public-client-id").with_endpoints(mock_endpoints(&base_url));

    let (tx, rx) = oneshot::channel::<String>();
    let mut tx_opt = Some(tx);

    // 后台模拟浏览器访问本地回环回调地址
    let browser_sim = tokio::spawn(async move {
        if let Ok(authorize_url) = rx.await
            && let Ok(parsed) = Url::parse(&authorize_url)
        {
            let mut redirect_uri = None;
            let mut state = None;
            for (k, v) in parsed.query_pairs() {
                if k == "redirect_uri" {
                    redirect_uri = Some(v.into_owned());
                } else if k == "state" {
                    state = Some(v.into_owned());
                }
            }
            if let (Some(redirect), Some(csrf_state)) = (redirect_uri, state) {
                let callback_url = format!("{redirect}?code=mock-auth-code&state={csrf_state}");
                drop(reqwest::Client::default().get(callback_url).send().await);
            }
        }
    });

    let summary = service
        .login_microsoft_pkce_loopback(
            client.clone(),
            config.clone(),
            silex_core::auth::MicrosoftPkceLoopbackOptions {
                callback_port: 0,
                callback_path: "/callback",
                timeout: Duration::from_secs(10),
                set_active: true,
            },
            |url| {
                if let Some(sender) = tx_opt.take() {
                    drop(sender.send(url.to_owned()));
                }
            },
            |_| {},
        )
        .await?;
    drop(browser_sim.await);

    assert_eq!(summary.username, "PkcePlayer");

    // 令牌剩余 60 秒，使用 10 秒提前量不应触发刷新
    assert!(!AccountService::microsoft_token_needs_refresh(
        &summary,
        Duration::from_secs(10)
    ));
    let untouched = service
        .ensure_microsoft_session_fresh(
            summary.record_id,
            client.clone(),
            config.clone(),
            Duration::from_secs(10),
            |_| {},
        )
        .await?;
    assert_eq!(untouched, summary);

    // 挂载刷新阶段返回的新令牌，并使用 300 秒提前量触发静默续期
    server.reset().await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "token_type": "Bearer",
            "scope": "XboxLive.signin offline_access",
            "expires_in": 3600,
            "access_token": "ms-oauth-refreshed-access",
            "refresh_token": "ms-oauth-pkce-refresh-v2"
        })))
        .mount(&server)
        .await;
    mount_xbox_and_mc_chain(&server, "mc-jwt-refreshed", 86_400, "PkcePlayer").await;

    let refreshed = service
        .ensure_microsoft_session_fresh(
            summary.record_id,
            client,
            config,
            Duration::from_secs(300),
            |_| {},
        )
        .await?;
    assert!(
        refreshed.token_expires_at.unwrap_or_default()
            > summary.token_expires_at.unwrap_or_default()
    );

    let updated_secrets =
        service
            .load_secrets(summary.record_id)?
            .ok_or_else(|| CoreError::Vault {
                kind: silex_core::VaultErrorKind::Read,
                detail: "expected refreshed secrets".to_owned(),
            })?;
    assert_eq!(
        updated_secrets
            .access_token
            .as_ref()
            .map(SecretToken::expose_secret),
        Some("mc-jwt-refreshed")
    );
    assert_eq!(
        updated_secrets
            .refresh_token
            .as_ref()
            .map(SecretToken::expose_secret),
        Some("ms-oauth-pkce-refresh-v2")
    );
    Ok(())
}

#[tokio::test]
async fn blank_microsoft_client_id_is_rejected_without_hardcoded_fallback() -> Result<()> {
    let guard = TempDirGuard::new("ms-blank-client-id")?;
    let paths = LauncherPaths::from_root(guard.path());
    let mut service = AccountService::with_vault(
        AccountStore::from_paths(&paths),
        Arc::new(InMemoryVault::new()),
    );

    let err = service
        .login_microsoft_device_code(
            reqwest::Client::default(),
            MicrosoftAuthConfig::new("   "),
            true,
            |_| {},
            |_| {},
        )
        .await;
    assert!(matches!(err, Err(CoreError::InvalidConfig { .. })));
    Ok(())
}

/// 模拟始终不可用的 OS Keyring，用于验证故障拦截与显式内存会话降级。
struct FailingVault;

impl CredentialVault for FailingVault {
    fn store(&self, _record_id: Uuid, _secrets: &StoredSecrets) -> Result<()> {
        Err(CoreError::KeyringUnavailable {
            detail: "simulated unavailable keyring".to_owned(),
        })
    }

    fn load(&self, _record_id: Uuid) -> Result<Option<StoredSecrets>> {
        Err(CoreError::KeyringUnavailable {
            detail: "simulated unavailable keyring".to_owned(),
        })
    }

    fn delete(&self, _record_id: Uuid) -> Result<()> {
        Err(CoreError::KeyringUnavailable {
            detail: "simulated unavailable keyring".to_owned(),
        })
    }
}

#[test]
fn account_service_crud_and_vault_cleanup() -> Result<()> {
    let guard = TempDirGuard::new("acct-service-crud")?;
    let paths = LauncherPaths::from_root(guard.path());
    let store = AccountStore::from_paths(&paths);
    let vault = Arc::new(InMemoryVault::new());
    let mut service = AccountService::with_vault(store, Arc::<InMemoryVault>::clone(&vault));

    let offline = service.add_offline_account("Steve", true)?;
    let offline_id = offline.record_id;
    assert_eq!(
        offline.profile_uuid.to_string(),
        "5627dd98-e6be-3c21-b8a8-e92344183641"
    );

    // 重复添加同名离线账号应复用 record_id 而非产生重复记录
    let offline_again = service.add_offline_account("Steve", true)?;
    assert_eq!(offline_again.record_id, offline_id);
    assert_eq!(service.list_accounts()?.len(), 1);

    let ms_id = Uuid::new_v4();
    let ms = AccountSummary {
        record_id: ms_id,
        username: "Alex".to_owned(),
        profile_uuid: Uuid::new_v4(),
        kind: AccountKind::Microsoft,
        skin_url: Some("https://textures.minecraft.net/texture/demo".to_owned()),
        token_expires_at: Some(1_900_000_000),
        offline_skin_id: None,
        offline_skin_variant: None,
    };
    let secrets = StoredSecrets {
        access_token: Some(SecretToken::new("ms-access-secret")),
        refresh_token: Some(SecretToken::new("ms-refresh-secret")),
        client_token: None,
    };
    service.upsert_account(ms, Some(&secrets), false)?;

    // 验证 accounts.toml 不包含任何敏感令牌原文
    let raw_toml = fs::read_to_string(paths.accounts_file()).map_err(|source| CoreError::Io {
        path: paths.accounts_file(),
        source,
    })?;
    assert!(!raw_toml.contains("ms-access-secret"));
    assert!(!raw_toml.contains("ms-refresh-secret"));

    assert_eq!(service.list_accounts()?.len(), 2);
    assert_eq!(
        service.active_account()?.map(|item| item.record_id),
        Some(offline_id)
    );

    service.set_active_account(ms_id)?;
    assert_eq!(
        service.active_account()?.map(|item| item.record_id),
        Some(ms_id)
    );
    assert!(service.load_secrets(ms_id)?.is_some());

    // 删除微软账号后联动清理凭据库并自动回切活跃账号
    let removed = service.remove_account(ms_id)?;
    assert_eq!(removed.map(|item| item.record_id), Some(ms_id));
    assert!(vault.load(ms_id)?.is_none());
    assert_eq!(
        service.active_account()?.map(|item| item.record_id),
        Some(offline_id)
    );
    Ok(())
}

#[test]
fn keyring_unavailable_blocks_disk_write_until_explicit_memory_fallback() -> Result<()> {
    let guard = TempDirGuard::new("acct-service-fallback")?;
    let paths = LauncherPaths::from_root(guard.path());
    let store = AccountStore::from_paths(&paths);
    let mut service = AccountService::with_vault(store, Arc::new(FailingVault));

    let ms_id = Uuid::new_v4();
    let ms = AccountSummary {
        record_id: ms_id,
        username: "Notch".to_owned(),
        profile_uuid: Uuid::new_v4(),
        kind: AccountKind::Microsoft,
        skin_url: None,
        token_expires_at: None,
        offline_skin_id: None,
        offline_skin_variant: None,
    };
    let secrets = StoredSecrets {
        access_token: Some(SecretToken::new("secret-token-should-not-hit-disk")),
        refresh_token: None,
        client_token: None,
    };

    let err = service.upsert_account(ms.clone(), Some(&secrets), true);
    assert!(matches!(err, Err(CoreError::KeyringUnavailable { .. })));
    assert!(!paths.accounts_file().exists());

    // 显式切换到内存临时会话后可正常登录使用，但仍绝不落盘
    service.switch_to_in_memory_session()?;
    assert_eq!(service.vault_mode(), VaultMode::InMemorySession);

    service.upsert_account(ms, Some(&secrets), true)?;
    assert!(!paths.accounts_file().exists());
    assert_eq!(service.list_accounts()?.len(), 1);
    assert_eq!(
        service
            .load_secrets(ms_id)?
            .and_then(|s| s.access_token)
            .map(|t| t.expose_secret().to_owned()),
        Some("secret-token-should-not-hit-disk".to_owned())
    );
    Ok(())
}

#[test]
fn switch_to_in_memory_session_rejects_corrupted_accounts_without_backup() -> Result<()> {
    let guard = TempDirGuard::new("acct-service-corrupted-switch")?;
    let paths = LauncherPaths::from_root(guard.path());
    let accounts_path = paths.accounts_file();
    if let Some(parent) = accounts_path.parent() {
        fs::create_dir_all(parent).map_err(|source| CoreError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let corrupted_content = "[[accounts\nnot valid toml = ";
    fs::write(&accounts_path, corrupted_content).map_err(|source| CoreError::Io {
        path: accounts_path.clone(),
        source,
    })?;

    let mut backup_os = accounts_path.as_os_str().to_os_string();
    backup_os.push(".corrupted.bak");
    let backup_path = PathBuf::from(backup_os);

    let store = AccountStore::from_paths(&paths);
    let mut service = AccountService::with_vault(store, Arc::new(FailingVault));

    let err = service.switch_to_in_memory_session();
    assert!(matches!(err, Err(CoreError::InvalidConfig { .. })));
    assert_eq!(service.vault_mode(), VaultMode::Persistent);
    assert!(!backup_path.exists());

    let untouched = fs::read_to_string(&accounts_path).map_err(|source| CoreError::Io {
        path: accounts_path,
        source,
    })?;
    assert_eq!(untouched, corrupted_content);
    Ok(())
}

#[test]
fn remove_account_succeeds_when_keyring_unavailable() -> Result<()> {
    let guard = TempDirGuard::new("acct-service-remove-unavailable")?;
    let paths = LauncherPaths::from_root(guard.path());
    let store = AccountStore::from_paths(&paths);

    let ms_id = Uuid::new_v4();
    let index = AccountsIndex {
        active_account_id: Some(ms_id),
        accounts: vec![AccountSummary {
            record_id: ms_id,
            username: "LockedOut".to_owned(),
            profile_uuid: Uuid::new_v4(),
            kind: AccountKind::Microsoft,
            skin_url: None,
            token_expires_at: None,
            offline_skin_id: None,
            offline_skin_variant: None,
        }],
    };
    store.save(&index)?;

    let mut service = AccountService::with_vault(store, Arc::new(FailingVault));
    let removed = service.remove_account(ms_id)?;
    assert_eq!(removed.map(|item| item.record_id), Some(ms_id));
    assert!(service.list_accounts()?.is_empty());
    Ok(())
}

#[test]
fn upsert_account_cleans_up_orphaned_secrets_when_index_save_fails() -> Result<()> {
    let guard = TempDirGuard::new("acct-service-orphan-cleanup")?;
    let paths = LauncherPaths::from_root(guard.path());
    let accounts_path = paths.accounts_file();
    // 在 accounts.toml 路径创建同名目录，使原子重命名落盘确定失败
    fs::create_dir_all(&accounts_path).map_err(|source| CoreError::Io {
        path: accounts_path.clone(),
        source,
    })?;

    let vault = Arc::new(InMemoryVault::new());
    let store = AccountStore::from_paths(&paths);
    let mut service = AccountService::with_vault(store, Arc::<InMemoryVault>::clone(&vault));

    let ms_id = Uuid::new_v4();
    let ms = AccountSummary {
        record_id: ms_id,
        username: "OrphanCheck".to_owned(),
        profile_uuid: Uuid::new_v4(),
        kind: AccountKind::Microsoft,
        skin_url: None,
        token_expires_at: None,
        offline_skin_id: None,
        offline_skin_variant: None,
    };
    let secrets = StoredSecrets {
        access_token: Some(SecretToken::new("should-be-cleaned-up")),
        refresh_token: None,
        client_token: None,
    };

    let err = service.upsert_account(ms, Some(&secrets), true);
    assert!(err.is_err());
    assert!(vault.load(ms_id)?.is_none());
    Ok(())
}

#[test]
fn set_offline_skin_persists_and_survives_re_adding_same_offline_user() -> Result<()> {
    use silex_core::skin::SkinModelVariant;

    let guard = TempDirGuard::new("acct-service-offline-skin")?;
    let paths = LauncherPaths::from_root(guard.path());
    let store = AccountStore::from_paths(&paths);
    let mut service = AccountService::with_vault(store, Arc::new(InMemoryVault::new()));

    let offline = service.add_offline_account("PaperKoi", true)?;
    assert_eq!(offline.offline_skin_id, None);
    assert_eq!(offline.offline_skin_variant, None);

    let skin_id = Uuid::new_v4();
    let updated = service.set_offline_skin(
        offline.record_id,
        Some(skin_id),
        Some(SkinModelVariant::Slim),
    )?;
    assert_eq!(updated.offline_skin_id, Some(skin_id));
    assert_eq!(updated.offline_skin_variant, Some(SkinModelVariant::Slim));

    // 重新读取磁盘索引确认持久化生效
    let reloaded = service.get_account(offline.record_id)?;
    assert_eq!(
        reloaded.as_ref().and_then(|a| a.offline_skin_id),
        Some(skin_id)
    );
    assert_eq!(
        reloaded.as_ref().and_then(|a| a.offline_skin_variant),
        Some(SkinModelVariant::Slim)
    );

    // 重复添加同名离线账号应保留已绑定的本地皮肤
    let readded = service.add_offline_account("PaperKoi", true)?;
    assert_eq!(readded.record_id, offline.record_id);
    assert_eq!(readded.offline_skin_id, Some(skin_id));
    assert_eq!(readded.offline_skin_variant, Some(SkinModelVariant::Slim));

    // 清除离线皮肤绑定
    let cleared = service.set_offline_skin(offline.record_id, None, None)?;
    assert_eq!(cleared.offline_skin_id, None);
    assert_eq!(cleared.offline_skin_variant, None);
    Ok(())
}

#[test]
fn update_account_skin_url_persists_and_clears() -> Result<()> {
    let guard = TempDirGuard::new("acct-service-skin-url")?;
    let paths = LauncherPaths::from_root(guard.path());
    let store = AccountStore::from_paths(&paths);
    let mut service = AccountService::with_vault(store, Arc::new(InMemoryVault::new()));

    let ms_id = Uuid::new_v4();
    let ms = AccountSummary {
        record_id: ms_id,
        username: "SkinTester".to_owned(),
        profile_uuid: Uuid::new_v4(),
        kind: AccountKind::Microsoft,
        skin_url: Some("https://textures.minecraft.net/texture/old".to_owned()),
        token_expires_at: Some(1_900_000_000),
        offline_skin_id: None,
        offline_skin_variant: None,
    };
    service.upsert_account(ms, None, true)?;

    let new_url = "https://textures.minecraft.net/texture/updated".to_owned();
    let updated = service.update_account_skin_url(ms_id, Some(new_url.clone()))?;
    assert_eq!(updated.skin_url.as_deref(), Some(new_url.as_str()));

    let reloaded = service.get_account(ms_id)?;
    assert_eq!(
        reloaded.as_ref().and_then(|a| a.skin_url.as_deref()),
        Some(new_url.as_str())
    );

    let cleared = service.update_account_skin_url(ms_id, None)?;
    assert_eq!(cleared.skin_url, None);
    assert_eq!(service.get_account(ms_id)?.and_then(|a| a.skin_url), None);

    let missing = service.update_account_skin_url(Uuid::new_v4(), Some(new_url));
    assert!(matches!(missing, Err(CoreError::InvalidConfig { .. })));
    Ok(())
}

#[tokio::test]
async fn force_refresh_microsoft_session_refreshes_even_before_expiry() -> Result<()> {
    let server = MockServer::start().await;
    let base_url = server.uri();

    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "token_type": "Bearer",
            "scope": "XboxLive.signin offline_access",
            "expires_in": 3600,
            "access_token": "ms-oauth-forced-access",
            "refresh_token": "ms-oauth-forced-refresh-v2"
        })))
        .mount(&server)
        .await;
    mount_xbox_and_mc_chain(&server, "mc-jwt-forced", 86_400, "ForceRefreshUser").await;

    let guard = TempDirGuard::new("ms-force-refresh")?;
    let paths = LauncherPaths::from_root(guard.path());
    let mut service = AccountService::with_vault(
        AccountStore::from_paths(&paths),
        Arc::new(InMemoryVault::new()),
    );

    // 写入一个本地看起来远未过期的账号，验证 force_refresh 仍会强制换取新令牌
    let record_id = Uuid::new_v4();
    let far_future = mc_authkit::jiff::Timestamp::now().as_second() + 86_400;
    let summary = AccountSummary {
        record_id,
        username: "ForceRefreshUser".to_owned(),
        profile_uuid: Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap(),
        kind: AccountKind::Microsoft,
        skin_url: Some("https://textures.minecraft.net/texture/old".to_owned()),
        token_expires_at: Some(far_future),
        offline_skin_id: None,
        offline_skin_variant: None,
    };
    let secrets = StoredSecrets {
        access_token: Some(SecretToken::new("mc-jwt-stale")),
        refresh_token: Some(SecretToken::new("ms-oauth-refresh-v1")),
        client_token: None,
    };
    service.upsert_account(summary.clone(), Some(&secrets), true)?;
    assert!(!AccountService::microsoft_token_needs_refresh(
        &summary,
        Duration::from_secs(300)
    ));

    let client = reqwest::Client::default();
    let config =
        MicrosoftAuthConfig::new("test-public-client-id").with_endpoints(mock_endpoints(&base_url));
    let refreshed = service
        .force_refresh_microsoft_session(record_id, client, config, |_| {})
        .await?;
    assert_eq!(
        refreshed.skin_url.as_deref(),
        Some("https://textures.minecraft.net/texture/demo-skin")
    );

    let updated_secrets = service
        .load_secrets(record_id)?
        .ok_or_else(|| CoreError::Vault {
            kind: silex_core::VaultErrorKind::Read,
            detail: "expected forced refreshed secrets".to_owned(),
        })?;
    assert_eq!(
        updated_secrets
            .access_token
            .as_ref()
            .map(SecretToken::expose_secret),
        Some("mc-jwt-forced")
    );
    Ok(())
}
