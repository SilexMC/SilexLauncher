//! `auth` 子命令的微软正版登录处理（Device Code 与 PKCE 本地回环回调）。

use std::time::Duration;

use silex_core::Result;
use silex_core::auth::AccountService;
use silex_core::auth::mc_authkit::microsoft::MicrosoftAuthConfig;
use silex_core::config::LauncherPaths;

use super::{build_configured_client, print_summary};

/// SilexLauncher 官方默认公开 Azure App Client ID（OAuth 2.0 Public Client，非机密）。
const DEFAULT_MICROSOFT_CLIENT_ID: &str = "c7ed5fd1-6fc9-4702-a507-748d25bb1e8b";

/// 执行微软 OAuth2 Device Code Flow 登录流程。
pub(super) async fn run_ms_device(
    service: &mut AccountService,
    paths: &LauncherPaths,
    client_id: Option<String>,
) -> Result<()> {
    let client = build_configured_client(paths)?;
    let config = MicrosoftAuthConfig::new(resolve_microsoft_client_id(client_id));
    let summary = service
        .login_microsoft_device_code(
            client,
            config,
            true,
            |prompt| {
                println!("请在浏览器打开：{}", prompt.verification_uri);
                println!("并输入一次性设备代码：{}", prompt.user_code);
            },
            |step| {
                println!("[微软认证阶段] {step:?}");
            },
        )
        .await?;
    println!("微软正版登录成功（凭据已写入 OS Keyring）：");
    print_summary(&summary, true);
    Ok(())
}

/// 执行微软 OAuth2 Authorization Code + PKCE 本地回环回调登录流程。
pub(super) async fn run_ms_pkce(
    service: &mut AccountService,
    paths: &LauncherPaths,
    client_id: Option<String>,
    port: u16,
    callback_path: &str,
    timeout_secs: u64,
) -> Result<()> {
    let client = build_configured_client(paths)?;
    let config = MicrosoftAuthConfig::new(resolve_microsoft_client_id(client_id));
    let summary = service
        .login_microsoft_pkce_loopback(
            client,
            config,
            port,
            callback_path,
            Duration::from_secs(timeout_secs.max(10)),
            true,
            |authorize_url| {
                println!("请在浏览器打开以下授权链接完成登录：");
                println!("{authorize_url}");
            },
            |step| {
                println!("[微软认证阶段] {step:?}");
            },
        )
        .await?;
    println!("微软正版 PKCE 登录成功（凭据已写入 OS Keyring）：");
    print_summary(&summary, true);
    Ok(())
}

/// 按“命令行覆写 -> 运行期环境变量 -> 编译期环境变量 -> 官方默认公开 ID”顺序解析微软 Client ID。
fn resolve_microsoft_client_id(cli_override: Option<String>) -> String {
    if let Some(id) = cli_override
        && !id.trim().is_empty()
    {
        return id;
    }
    if let Ok(runtime_id) = std::env::var("SILEX_MS_CLIENT_ID")
        && !runtime_id.trim().is_empty()
    {
        return runtime_id;
    }
    if let Some(compile_id) = option_env!("SILEX_MS_CLIENT_ID")
        && !compile_id.trim().is_empty()
    {
        return compile_id.to_owned();
    }
    DEFAULT_MICROSOFT_CLIENT_ID.to_owned()
}
