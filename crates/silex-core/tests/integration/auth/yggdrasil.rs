//! `AccountService` Yggdrasil / ALI 外置登录集成测试（基于 `wiremock` 与 `InMemoryVault`）。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use silex_core::auth::mc_authkit::SecretToken;
use silex_core::auth::mc_authkit::yggdrasil::ali::encode_prefetched_metadata;
use silex_core::auth::{
    AccountKind, AccountService, AccountStore, AccountSummary, InMemoryVault, StoredSecrets,
    YggdrasilLoginOutcome,
};
use silex_core::config::LauncherPaths;
use silex_core::{CoreError, Result};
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
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn yggdrasil_single_profile_ali_discovery_validate_and_refresh() -> Result<()> {
    let server = MockServer::start().await;
    let raw_meta = r#"{"meta":{"serverName":"SilexSkin"},"skinDomains":["example.invalid"]}"#;
    let expected_prefetched = encode_prefetched_metadata(raw_meta);

    // 根路径返回 ALI 重定向头指向 /api/yggdrasil/
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("X-Authlib-Injector-API-Location", "/api/yggdrasil/"),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/yggdrasil/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(raw_meta))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/yggdrasil/authserver/authenticate"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "accessToken": "ygg-access-v1",
            "clientToken": "ygg-client-1",
            "selectedProfile": {
                "id": "069a79f444e94726a5befca90e38aaf5",
                "name": "SoloPlayer"
            },
            "availableProfiles": [
                {
                    "id": "069a79f444e94726a5befca90e38aaf5",
                    "name": "SoloPlayer"
                }
            ]
        })))
        .mount(&server)
        .await;

    let guard = TempDirGuard::new("ygg-single")?;
    let paths = LauncherPaths::from_root(guard.path());
    let mut service = AccountService::with_vault(
        AccountStore::from_paths(&paths),
        Arc::new(InMemoryVault::new()),
    );
    let client = reqwest::Client::default();

    let outcome = service
        .login_yggdrasil(
            client.clone(),
            &server.uri(),
            "solo@example.invalid",
            "secret-pass",
            true,
        )
        .await?;

    let summary = match outcome {
        YggdrasilLoginOutcome::Authenticated(summary) => summary,
        YggdrasilLoginOutcome::NeedsProfileSelection(_) => {
            return Err(CoreError::InvalidMetadata {
                detail: "expected direct authentication for single profile".to_owned(),
            });
        }
    };

    assert_eq!(summary.username, "SoloPlayer");
    let expected_api_root = format!("{}/api/yggdrasil/", server.uri());
    assert_eq!(
        summary.kind,
        AccountKind::Yggdrasil {
            api_root: expected_api_root,
            prefetched_base64: Some(expected_prefetched),
        }
    );

    // 验证 accounts.toml 不落盘任何敏感令牌
    let disk_toml = fs::read_to_string(paths.accounts_file()).map_err(|source| CoreError::Io {
        path: paths.accounts_file(),
        source,
    })?;
    assert!(!disk_toml.contains("ygg-access-v1"));
    assert!(!disk_toml.contains("ygg-client-1"));

    // 验证凭据库完整保存 access_token 与 client_token
    let secrets = service
        .load_secrets(summary.record_id)?
        .ok_or_else(|| CoreError::Vault {
            kind: silex_core::VaultErrorKind::Read,
            detail: "expected stored yggdrasil secrets".to_owned(),
        })?;
    assert_eq!(
        secrets
            .access_token
            .as_ref()
            .map(SecretToken::expose_secret),
        Some("ygg-access-v1")
    );
    assert_eq!(
        secrets
            .client_token
            .as_ref()
            .map(SecretToken::expose_secret),
        Some("ygg-client-1")
    );

    // 1. validate 返回 204 时不调用 refresh，直接返回原摘要
    Mock::given(method("POST"))
        .and(path("/api/yggdrasil/authserver/validate"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    let still_valid = service
        .ensure_yggdrasil_session_fresh(summary.record_id, client.clone())
        .await?;
    assert_eq!(still_valid, summary);

    // 2. validate 返回 403 时自动调用 refresh 并回写凭据库与新角色名
    server.reset().await;
    Mock::given(method("POST"))
        .and(path("/api/yggdrasil/authserver/validate"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/yggdrasil/authserver/refresh"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "accessToken": "ygg-access-v2",
            "clientToken": "ygg-client-1",
            "selectedProfile": {
                "id": "069a79f444e94726a5befca90e38aaf5",
                "name": "SoloRenamed"
            }
        })))
        .mount(&server)
        .await;

    let refreshed = service
        .ensure_yggdrasil_session_fresh(summary.record_id, client)
        .await?;
    assert_eq!(refreshed.record_id, summary.record_id);
    assert_eq!(refreshed.username, "SoloRenamed");

    let refreshed_secrets =
        service
            .load_secrets(summary.record_id)?
            .ok_or_else(|| CoreError::Vault {
                kind: silex_core::VaultErrorKind::Read,
                detail: "expected refreshed yggdrasil secrets".to_owned(),
            })?;
    assert_eq!(
        refreshed_secrets
            .access_token
            .as_ref()
            .map(SecretToken::expose_secret),
        Some("ygg-access-v2")
    );
    Ok(())
}

#[tokio::test]
async fn yggdrasil_multi_profile_selection_and_dedup_upsert() -> Result<()> {
    let server = MockServer::start().await;
    let raw_meta = r#"{"meta":{"serverName":"MultiSkin"}}"#;

    Mock::given(method("GET"))
        .and(path("/api/yggdrasil"))
        .respond_with(ResponseTemplate::new(200).set_body_string(raw_meta))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/yggdrasil/authserver/authenticate"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "accessToken": "ygg-unbound-access",
            "clientToken": "ygg-multi-client",
            "selectedProfile": null,
            "availableProfiles": [
                {
                    "id": "11111111111111111111111111111111",
                    "name": "BuilderOne"
                },
                {
                    "id": "22222222222222222222222222222222",
                    "name": "MinerTwo"
                }
            ]
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/yggdrasil/authserver/refresh"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "accessToken": "ygg-bound-access-2",
            "clientToken": "ygg-multi-client",
            "selectedProfile": {
                "id": "22222222222222222222222222222222",
                "name": "MinerTwo"
            }
        })))
        .mount(&server)
        .await;

    let guard = TempDirGuard::new("ygg-multi")?;
    let paths = LauncherPaths::from_root(guard.path());
    let mut service = AccountService::with_vault(
        AccountStore::from_paths(&paths),
        Arc::new(InMemoryVault::new()),
    );
    let client = reqwest::Client::default();
    let api_url = format!("{}/api/yggdrasil", server.uri());

    let outcome = service
        .login_yggdrasil(
            client.clone(),
            &api_url,
            "multi@example.invalid",
            "pass123",
            true,
        )
        .await?;

    let selection = match outcome {
        YggdrasilLoginOutcome::NeedsProfileSelection(selection) => selection,
        YggdrasilLoginOutcome::Authenticated(_) => {
            return Err(CoreError::InvalidMetadata {
                detail: "expected multi-profile selection outcome".to_owned(),
            });
        }
    };

    assert_eq!(selection.available_profiles().len(), 2);
    assert!(selection.prefetched_base64().is_some());
    let chosen_id = selection.available_profiles()[1].id;

    let first_summary = service
        .complete_yggdrasil_profile_selection(&client, selection, chosen_id, true)
        .await?;
    assert_eq!(first_summary.username, "MinerTwo");
    assert_eq!(first_summary.profile_uuid, chosen_id);

    // 再次登录同一服务器的同一角色应复用 record_id，不产生重复条目
    let second_outcome = service
        .login_yggdrasil(
            client.clone(),
            &api_url,
            "multi@example.invalid",
            "pass123",
            true,
        )
        .await?;
    let second_selection = match second_outcome {
        YggdrasilLoginOutcome::NeedsProfileSelection(sel) => sel,
        YggdrasilLoginOutcome::Authenticated(_) => {
            return Err(CoreError::InvalidMetadata {
                detail: "expected multi-profile selection on second login".to_owned(),
            });
        }
    };
    let second_summary = service
        .complete_yggdrasil_profile_selection(&client, second_selection, chosen_id, true)
        .await?;

    assert_eq!(second_summary.record_id, first_summary.record_id);
    assert_eq!(service.list_accounts()?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn yggdrasil_refresh_preserves_existing_skin_url_when_response_omits_skin() -> Result<()> {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/yggdrasil/authserver/validate"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/yggdrasil/authserver/refresh"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "accessToken": "ygg-access-refreshed",
            "clientToken": "ygg-client-skin",
            "selectedProfile": {
                "id": "069a79f444e94726a5befca90e38aaf5",
                "name": "SkinPlayer"
            }
        })))
        .mount(&server)
        .await;

    let guard = TempDirGuard::new("ygg-skin-preserve")?;
    let paths = LauncherPaths::from_root(guard.path());
    let mut service = AccountService::with_vault(
        AccountStore::from_paths(&paths),
        Arc::new(InMemoryVault::new()),
    );

    let record_id = Uuid::new_v4();
    let expected_skin = "https://textures.example.invalid/skin/keep-me.png";
    let api_root = format!("{}/api/yggdrasil/", server.uri());
    let summary = AccountSummary {
        record_id,
        username: "SkinPlayer".to_owned(),
        profile_uuid: Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").map_err(|err| {
            CoreError::InvalidConfig {
                detail: err.to_string(),
            }
        })?,
        kind: AccountKind::Yggdrasil {
            api_root,
            prefetched_base64: None,
        },
        skin_url: Some(expected_skin.to_owned()),
        token_expires_at: None,
        offline_skin_id: None,
        offline_skin_variant: None,
    };
    let secrets = StoredSecrets {
        access_token: Some(SecretToken::new("ygg-access-old")),
        refresh_token: None,
        client_token: Some(SecretToken::new("ygg-client-skin")),
    };
    service.upsert_account(summary, Some(&secrets), true)?;

    let refreshed = service
        .ensure_yggdrasil_session_fresh(record_id, reqwest::Client::default())
        .await?;
    assert_eq!(refreshed.skin_url.as_deref(), Some(expected_skin));
    Ok(())
}
