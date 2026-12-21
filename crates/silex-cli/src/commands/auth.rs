//! `auth` 子命令：离线、微软正版与 Yggdrasil 外置登录调试入口。

use std::io::{self, Write};
use std::time::Duration;

use clap::Subcommand;
use silex_core::auth::mc_authkit::microsoft::MicrosoftAuthConfig;
use silex_core::auth::{
    AccountKind, AccountService, AccountStore, AccountSummary, PendingYggdrasilSelection,
    YggdrasilLoginOutcome,
};
use silex_core::config::{ConfigStore, LauncherPaths};
use silex_core::net::{HttpClientOptions, build_http_client};
use silex_core::{CoreError, Result};
use uuid::Uuid;

/// SilexLauncher 官方默认公开 Azure App Client ID（OAuth 2.0 Public Client，非机密）。
const DEFAULT_MICROSOFT_CLIENT_ID: &str = "c7ed5fd1-6fc9-4702-a507-748d25bb1e8b";

/// `auth` 子命令具体动作。
#[derive(Debug, Subcommand)]
pub(crate) enum AuthAction {
    /// 列出已登记的非敏感账号列表与当前活跃账号。
    List,
    /// 添加或更新一个离线账号（UUIDv3）。
    Offline {
        /// 游戏角色名。
        username: String,
    },
    /// 删除指定 `record_id` 对应的账号并清理其 OS Keyring 凭据。
    Remove {
        /// 账号内部记录 ID（UUID）。
        record_id: Uuid,
    },
    /// 切换当前活跃账号。
    Use {
        /// 账号内部记录 ID（UUID）。
        record_id: Uuid,
    },
    /// 通过微软 OAuth2 Device Code Flow 登录并存入 OS Keyring。
    MsDevice {
        /// 可选覆写 Azure Public Client ID（默认读取 `SILEX_MS_CLIENT_ID` 或官方公开 ID）。
        #[arg(long)]
        client_id: Option<String>,
    },
    /// 通过微软 OAuth2 Authorization Code + PKCE 本地回环回调登录并存入 OS Keyring。
    MsPkce {
        /// 可选覆写 Azure Public Client ID（默认读取 `SILEX_MS_CLIENT_ID` 或官方公开 ID）。
        #[arg(long)]
        client_id: Option<String>,
        /// 本地 `127.0.0.1` 回调监听端口（默认 0 表示自动分配空闲端口）。
        #[arg(long, default_value_t = 0)]
        port: u16,
        /// 本地回调路径（默认 `/callback`）。
        #[arg(long, default_value = "/callback")]
        callback_path: String,
        /// 等待浏览器回调的超时时间（秒）。
        #[arg(long, default_value_t = 180)]
        timeout_secs: u64,
    },
    /// 通过 Yggdrasil / authlib-injector（ALI）外置认证服务器登录并存入 OS Keyring。
    Yggdrasil {
        /// 认证服务器地址（支持根域名自动 ALI 探测或完整 API 根地址）。
        #[arg(long)]
        server: String,
        /// 外置账号用户名或邮箱。
        #[arg(long)]
        username: String,
        /// 外置账号密码（可选；未传入时依次读取 `SILEX_YGGDRASIL_PASSWORD` 或从标准输入读取）。
        #[arg(long)]
        password: Option<String>,
        /// 多角色账号预选的角色名称或 UUID（未传入时在终端交互选择）。
        #[arg(long)]
        profile: Option<String>,
    },
}

/// 执行 `auth` 子命令。
pub(crate) async fn run(action: AuthAction) -> Result<()> {
    let paths = LauncherPaths::resolve()?;
    let store = AccountStore::from_paths(&paths);
    let mut service = AccountService::with_os_keyring(store);

    match action {
        AuthAction::List => run_list(&service),
        AuthAction::Offline { username } => {
            let summary = service.add_offline_account(username, true)?;
            println!("已登记并选中离线账号：");
            print_summary(&summary, true);
            Ok(())
        }
        AuthAction::Remove { record_id } => match service.remove_account(record_id)? {
            Some(removed) => {
                println!(
                    "已移除账号：{} ({}) [record_id={}]",
                    removed.username,
                    kind_label(&removed.kind),
                    removed.record_id
                );
                Ok(())
            }
            None => Err(CoreError::InvalidConfig {
                detail: format!("未找到 record_id={record_id} 对应的账号"),
            }),
        },
        AuthAction::Use { record_id } => {
            let active = service.set_active_account(record_id)?;
            println!("已切换活跃账号：");
            print_summary(&active, true);
            Ok(())
        }
        AuthAction::MsDevice { client_id } => {
            let client = build_configured_client(&paths)?;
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
        AuthAction::MsPkce {
            client_id,
            port,
            callback_path,
            timeout_secs,
        } => {
            let client = build_configured_client(&paths)?;
            let config = MicrosoftAuthConfig::new(resolve_microsoft_client_id(client_id));
            let summary = service
                .login_microsoft_pkce_loopback(
                    client,
                    config,
                    port,
                    &callback_path,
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
        AuthAction::Yggdrasil {
            server,
            username,
            password,
            profile,
        } => run_yggdrasil(&mut service, &paths, &server, &username, password, profile).await,
    }
}

fn run_list(service: &AccountService) -> Result<()> {
    let outcome = service.load_index()?;
    println!(
        "账号索引路径: {}",
        service.store().accounts_path().display()
    );
    println!("加载状态: {:?}", outcome.status);
    if outcome.index.accounts.is_empty() {
        println!("当前暂无已登记账号。");
        return Ok(());
    }
    for account in &outcome.index.accounts {
        let is_active = outcome.index.active_account_id == Some(account.record_id);
        print_summary(account, is_active);
    }
    Ok(())
}

fn print_summary(summary: &AccountSummary, is_active: bool) {
    let marker = if is_active { "*" } else { " " };
    println!(
        "{marker} {} | {} | uuid={} | record_id={}",
        summary.username,
        kind_label(&summary.kind),
        summary.profile_uuid,
        summary.record_id
    );
}

fn kind_label(kind: &AccountKind) -> &'static str {
    match kind {
        AccountKind::Microsoft => "microsoft",
        AccountKind::Yggdrasil { .. } => "yggdrasil",
        AccountKind::Offline => "offline",
    }
}

fn build_configured_client(paths: &LauncherPaths) -> Result<reqwest::Client> {
    let config_store = ConfigStore::from_paths(paths);
    let outcome = config_store.load()?;
    build_http_client(&HttpClientOptions::from_app_config(&outcome.config))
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

async fn run_yggdrasil(
    service: &mut AccountService,
    paths: &LauncherPaths,
    server: &str,
    username: &str,
    password: Option<String>,
    preferred_profile: Option<String>,
) -> Result<()> {
    let client = build_configured_client(paths)?;
    let resolved_password = resolve_yggdrasil_password(password)?;
    let outcome = service
        .login_yggdrasil(client.clone(), server, username, &resolved_password, true)
        .await?;

    let summary = match outcome {
        YggdrasilLoginOutcome::Authenticated(summary) => summary,
        YggdrasilLoginOutcome::NeedsProfileSelection(selection) => {
            let profile_id = select_yggdrasil_profile(&selection, preferred_profile.as_deref())?;
            service
                .complete_yggdrasil_profile_selection(&client, selection, profile_id, true)
                .await?
        }
    };

    println!("Yggdrasil 外置登录成功（凭据已写入 OS Keyring）：");
    print_summary(&summary, true);
    Ok(())
}

fn resolve_yggdrasil_password(cli_override: Option<String>) -> Result<String> {
    if let Some(pwd) = cli_override
        && !pwd.is_empty()
    {
        return Ok(pwd);
    }
    if let Ok(env_pwd) = std::env::var("SILEX_YGGDRASIL_PASSWORD")
        && !env_pwd.is_empty()
    {
        return Ok(env_pwd);
    }
    print!("请输入 Yggdrasil 账号密码: ");
    io::stdout().flush().map_err(|source| CoreError::Io {
        path: "stdout".into(),
        source,
    })?;
    let mut input = String::new();
    io::stdin()
        .read_line(&mut input)
        .map_err(|source| CoreError::Io {
            path: "stdin".into(),
            source,
        })?;
    let password = input.trim_end_matches(['\r', '\n']).to_owned();
    if password.is_empty() {
        return Err(CoreError::InvalidConfig {
            detail: "Yggdrasil password must not be empty".to_owned(),
        });
    }
    Ok(password)
}

fn select_yggdrasil_profile(
    selection: &PendingYggdrasilSelection,
    preferred: Option<&str>,
) -> Result<Uuid> {
    let profiles = selection.available_profiles();
    if let Some(target) = preferred {
        let trimmed = target.trim();
        if let Ok(uuid) = Uuid::parse_str(trimmed)
            && profiles.iter().any(|p| p.id == uuid)
        {
            return Ok(uuid);
        }
        if let Some(found) = profiles
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(trimmed))
        {
            return Ok(found.id);
        }
        return Err(CoreError::InvalidConfig {
            detail: format!("未在可选角色列表中找到匹配角色 '{trimmed}'"),
        });
    }

    println!("检测到多个可选角色（API: {}）：", selection.api_url());
    for (idx, profile) in profiles.iter().enumerate() {
        println!("  [{}] {} (uuid={})", idx + 1, profile.name, profile.id);
    }
    print!("请输入角色序号（1-{}）或角色 UUID: ", profiles.len());
    io::stdout().flush().map_err(|source| CoreError::Io {
        path: "stdout".into(),
        source,
    })?;

    let mut line = String::new();
    io::stdin()
        .read_line(&mut line)
        .map_err(|source| CoreError::Io {
            path: "stdin".into(),
            source,
        })?;
    let choice = line.trim();
    if let Ok(index) = choice.parse::<usize>()
        && let Some(profile) = index.checked_sub(1).and_then(|i| profiles.get(i))
    {
        return Ok(profile.id);
    }
    if let Ok(uuid) = Uuid::parse_str(choice)
        && profiles.iter().any(|p| p.id == uuid)
    {
        return Ok(uuid);
    }
    Err(CoreError::InvalidConfig {
        detail: format!("无效的角色选择输入 '{choice}'"),
    })
}
