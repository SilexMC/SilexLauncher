//! 启动管线运行时辅助（Java 选择、Windows GPU 偏好、游戏语言同步、启动前命令与错误本地化）。

use rust_i18n::t;
use silex_core::CoreError;
use silex_core::config::{GameLanguageSyncMode, JavaSettingsConfig, StorageLayout};
use silex_core::instance::ResolvedInstanceSettings;
use silex_core::java::{
    JavaInstallation, detect_all_javas, inspect_java_executable, select_java_for_version,
};

#[cfg(target_os = "windows")]
pub(super) fn apply_prefer_java_exe(java: &mut JavaInstallation, prefer_java_exe: bool) {
    let Some(name) = java.executable.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    let target = if prefer_java_exe && name.eq_ignore_ascii_case("javaw.exe") {
        java.executable.with_file_name("java.exe")
    } else if !prefer_java_exe && name.eq_ignore_ascii_case("java.exe") {
        java.executable.with_file_name("javaw.exe")
    } else {
        return;
    };
    if target.is_file() {
        java.executable = target;
    }
}

#[cfg(not(target_os = "windows"))]
pub(super) fn apply_prefer_java_exe(_java: &mut JavaInstallation, _prefer_java_exe: bool) {}

#[cfg(target_os = "windows")]
pub(super) fn apply_windows_gpu_preference(java_exe: &std::path::Path, high_perf: bool) {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    let Ok(full_path) = std::fs::canonicalize(java_exe) else {
        return;
    };
    let path_str = full_path
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_owned();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok((key, _)) = hkcu.create_subkey(r"Software\Microsoft\DirectX\UserGpuPreferences") {
        let value = if high_perf {
            "GpuPreference=2;"
        } else {
            "GpuPreference=0;"
        };
        let _ = key.set_value(path_str, &value);
    }
}

#[cfg(not(target_os = "windows"))]
pub(super) fn apply_windows_gpu_preference(_java_exe: &std::path::Path, _high_perf: bool) {}

/// 按同步策略将启动器语言写入实例 `options.txt` 中的 `lang:` 字段。
pub(super) fn apply_game_language(
    instance_dir: &std::path::Path,
    mc_lang: &str,
    mode: GameLanguageSyncMode,
) {
    if matches!(mode, GameLanguageSyncMode::Off) {
        return;
    }

    let options_path = instance_dir.join("options.txt");
    let target_line = format!("lang:{mc_lang}");

    match mode {
        GameLanguageSyncMode::Off => {}
        GameLanguageSyncMode::FirstLaunchOnly => {
            if options_path.exists() {
                return;
            }
            let _ = std::fs::create_dir_all(instance_dir);
            let _ = std::fs::write(&options_path, format!("{target_line}\n"));
        }
        GameLanguageSyncMode::Always => {
            if let Ok(raw) = std::fs::read_to_string(&options_path) {
                let mut found = false;
                let mut changed = false;
                let mut lines: Vec<String> = raw
                    .lines()
                    .map(|line| {
                        if line.starts_with("lang:") {
                            found = true;
                            if line != target_line {
                                changed = true;
                                target_line.clone()
                            } else {
                                line.to_owned()
                            }
                        } else {
                            line.to_owned()
                        }
                    })
                    .collect();
                if !found {
                    lines.push(target_line);
                    changed = true;
                }
                if changed {
                    let mut out = lines.join("\n");
                    out.push('\n');
                    let _ = std::fs::write(&options_path, out);
                }
            } else {
                let _ = std::fs::create_dir_all(instance_dir);
                let _ = std::fs::write(&options_path, format!("{target_line}\n"));
            }
        }
    }
}

/// 在拉起游戏前执行用户配置的自定义前置命令。
pub(super) fn run_pre_launch_command(cmd_raw: &str, working_dir: &std::path::Path) {
    let trimmed = cmd_raw.trim();
    if trimmed.is_empty() {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("cmd.exe")
            .args(["/C", trimmed])
            .current_dir(working_dir)
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = std::process::Command::new("sh")
            .args(["-c", trimmed])
            .current_dir(working_dir)
            .status();
    }
}

/// 解析当前实例启动所需且版本兼容的 Java 运行时。
pub(super) fn resolve_java(
    layout: &StorageLayout,
    instance: &ResolvedInstanceSettings,
    java_cfg: &JavaSettingsConfig,
    required_major: u32,
) -> silex_core::Result<JavaInstallation> {
    if let Some(explicit) = instance.java_path.as_deref() {
        let java = inspect_java_executable(explicit).ok_or_else(|| CoreError::InvalidConfig {
            detail: format!("invalid_java_path:{}", explicit.display()),
        })?;
        java.ensure_compatible_with(required_major)?;
        return Ok(java);
    }
    if !java_cfg.auto_select
        && let Some(selected) = java_cfg.selected_java_path.as_deref()
    {
        let java = inspect_java_executable(selected).ok_or_else(|| CoreError::InvalidConfig {
            detail: format!("invalid_java_path:{}", selected.display()),
        })?;
        java.ensure_compatible_with(required_major)?;
        return Ok(java);
    }
    let mut installations = detect_all_javas(&layout.shared_runtimes_dir())?;
    for custom_path in &java_cfg.custom_java_paths {
        if let Some(java) = inspect_java_executable(custom_path)
            && !installations
                .iter()
                .any(|j| j.executable == java.executable)
        {
            installations.push(java);
        }
    }
    select_java_for_version(&installations, required_major).cloned()
}

/// 将 `silex-core` 强类型错误映射为面向玩家的本地化友好文案。
pub(crate) fn localize_core_error(err: &CoreError) -> String {
    match err {
        CoreError::KeyringUnavailable { .. } => t!("errors.keyring_unavailable").to_string(),
        CoreError::JavaVersionMismatch { required, found } => {
            format!("{} (Java {required} / {found})", t!("errors.java_mismatch"))
        }
        CoreError::Mirror { .. } | CoreError::DownloadFailed { .. } => {
            t!("errors.network_failed").to_string()
        }
        CoreError::InvalidConfig { detail } => {
            if let Some(path) = detail.strip_prefix("invalid_java_path:") {
                format!("{}: {path}", t!("errors.invalid_custom_java"))
            } else {
                format!("{}: {}", t!("home.launch_failed"), err)
            }
        }
        _ => format!("{}: {}", t!("home.launch_failed"), err),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/session_prepare.rs"]
mod tests;
