//! `auth` 子命令的 Yggdrasil / authlib-injector 外置认证与多角色选择处理。

use std::io::{self, Write};

use silex_core::auth::{AccountService, PendingYggdrasilSelection, YggdrasilLoginOutcome};
use silex_core::config::LauncherPaths;
use silex_core::{CoreError, Result};
use uuid::Uuid;

use super::{build_configured_client, print_summary};

/// 执行 Yggdrasil 外置认证登录流程并在多角色场景下完成选角。
pub(super) async fn run_yggdrasil(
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
    let input = read_stdin_line("请输入 Yggdrasil 账号密码: ")?;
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
    let prompt = format!("请输入角色序号（1-{}）或角色 UUID: ", profiles.len());
    let line = read_stdin_line(&prompt)?;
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

fn read_stdin_line(prompt: &str) -> Result<String> {
    print!("{prompt}");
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
    Ok(input)
}
