//! `auth` 子命令：离线、微软正版与 Yggdrasil 外置登录调试入口。

mod microsoft;
mod yggdrasil;

use clap::Subcommand;
use silex_core::auth::{AccountKind, AccountService, AccountStore, AccountSummary};
use silex_core::config::{ConfigStore, LauncherPaths};
use silex_core::net::{HttpClientOptions, build_http_client};
use silex_core::{CoreError, Result};
use uuid::Uuid;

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
            microsoft::run_ms_device(&mut service, &paths, client_id).await
        }
        AuthAction::MsPkce {
            client_id,
            port,
            callback_path,
            timeout_secs,
        } => {
            microsoft::run_ms_pkce(
                &mut service,
                &paths,
                client_id,
                port,
                &callback_path,
                timeout_secs,
            )
            .await
        }
        AuthAction::Yggdrasil {
            server,
            username,
            password,
            profile,
        } => {
            yggdrasil::run_yggdrasil(&mut service, &paths, &server, &username, password, profile)
                .await
        }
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

pub(super) fn print_summary(summary: &AccountSummary, is_active: bool) {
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

pub(super) fn build_configured_client(paths: &LauncherPaths) -> Result<reqwest::Client> {
    let config_store = ConfigStore::from_paths(paths);
    let outcome = config_store.load()?;
    build_http_client(&HttpClientOptions::from_app_config(&outcome.config))
}
