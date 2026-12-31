//! 启动前运行时准备辅助（Java 解析、Windows 偏好、游戏语言同步与自定义前置命令）。

use std::path::Path;

use crate::config::{GameLanguageSyncMode, JavaSettingsConfig, StorageLayout};
use crate::error::{CoreError, Result};
use crate::instance::ResolvedInstanceSettings;
use crate::java::{
    JavaInstallation, detect_all_javas, inspect_java_executable, select_java_for_version,
};

/// 根据用户偏好在 Windows 上切换同目录的 `java.exe` 与 `javaw.exe`。
///
/// 非 Windows 平台无操作。
#[cfg(target_os = "windows")]
pub fn apply_prefer_java_exe(java: &mut JavaInstallation, prefer_java_exe: bool) {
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

/// 根据用户偏好在 Windows 上切换同目录的 `java.exe` 与 `javaw.exe`。
///
/// 非 Windows 平台无操作。
#[cfg(not(target_os = "windows"))]
pub fn apply_prefer_java_exe(_java: &mut JavaInstallation, _prefer_java_exe: bool) {}

/// 在 Windows 上为目标 Java 可执行文件写入 DirectX 高性能 GPU 注册表偏好。
///
/// 写入失败仅记录警告，不阻断游戏启动。非 Windows 平台无操作。
#[cfg(target_os = "windows")]
pub fn apply_windows_gpu_preference(java_exe: &Path, high_perf: bool) {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    let full_path = match std::fs::canonicalize(java_exe) {
        Ok(path) => path,
        Err(err) => {
            tracing::warn!(
                path = %java_exe.display(),
                error = %err,
                "规范化 Java 路径失败，跳过 Windows GPU 偏好写入"
            );
            return;
        }
    };
    let path_str = full_path
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_owned();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = match hkcu.create_subkey(r"Software\Microsoft\DirectX\UserGpuPreferences") {
        Ok((key, _)) => key,
        Err(err) => {
            tracing::warn!(
                path = %path_str,
                error = %err,
                "打开 Windows GPU 偏好注册表键失败"
            );
            return;
        }
    };
    let value = if high_perf {
        "GpuPreference=2;"
    } else {
        "GpuPreference=0;"
    };
    if let Err(err) = key.set_value(&path_str, &value) {
        tracing::warn!(
            path = %path_str,
            high_perf,
            error = %err,
            "写入 Windows GPU 偏好注册表值失败"
        );
    }
}

/// 在 Windows 上为目标 Java 可执行文件写入 DirectX 高性能 GPU 注册表偏好。
///
/// 非 Windows 平台无操作。
#[cfg(not(target_os = "windows"))]
pub fn apply_windows_gpu_preference(_java_exe: &Path, _high_perf: bool) {}

/// 按同步策略将启动器语言写入实例 `options.txt` 中的 `lang:` 字段。
///
/// 写入失败仅记录警告，不阻断游戏启动。
pub fn apply_game_language(instance_dir: &Path, mc_lang: &str, mode: GameLanguageSyncMode) {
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
            write_fresh_options_lang(instance_dir, &options_path, &target_line);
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
                    if let Err(err) = std::fs::write(&options_path, out) {
                        tracing::warn!(
                            path = %options_path.display(),
                            error = %err,
                            "更新实例 options.txt 游戏语言失败"
                        );
                    }
                }
            } else {
                write_fresh_options_lang(instance_dir, &options_path, &target_line);
            }
        }
    }
}

/// 创建实例目录并写入仅含 `lang:` 的初始 `options.txt`。
fn write_fresh_options_lang(instance_dir: &Path, options_path: &Path, target_line: &str) {
    if let Err(err) = std::fs::create_dir_all(instance_dir) {
        tracing::warn!(
            dir = %instance_dir.display(),
            error = %err,
            "创建实例目录失败，跳过写入 options.txt 游戏语言"
        );
        return;
    }
    if let Err(err) = std::fs::write(options_path, format!("{target_line}\n")) {
        tracing::warn!(
            path = %options_path.display(),
            error = %err,
            "写入实例 options.txt 游戏语言失败"
        );
    }
}

/// 在拉起游戏前执行用户配置的自定义前置命令。
///
/// 执行失败或返回非零退出码时记录警告，不阻断游戏启动。
pub fn run_pre_launch_command(cmd_raw: &str, working_dir: &Path) {
    let trimmed = cmd_raw.trim();
    if trimmed.is_empty() {
        return;
    }

    #[cfg(target_os = "windows")]
    let status = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("cmd.exe")
            .args(["/C", trimmed])
            .current_dir(working_dir)
            .creation_flags(CREATE_NO_WINDOW)
            .status()
    };

    #[cfg(not(target_os = "windows"))]
    let status = std::process::Command::new("sh")
        .args(["-c", trimmed])
        .current_dir(working_dir)
        .status();

    match status {
        Ok(exit) if exit.success() => {}
        Ok(exit) => {
            tracing::warn!(
                working_dir = %working_dir.display(),
                exit_code = ?exit.code(),
                "启动前自定义命令以非零状态码退出"
            );
        }
        Err(err) => {
            tracing::warn!(
                working_dir = %working_dir.display(),
                error = %err,
                "执行启动前自定义命令失败"
            );
        }
    }
}

/// 解析当前实例启动所需且版本兼容的 Java 运行时。
///
/// 优先级：实例级显式 Java 路径 -> 全局手动指定的 Java 路径 -> 自动探测 + 自定义路径池择优匹配。
pub fn resolve_java(
    layout: &StorageLayout,
    instance: &ResolvedInstanceSettings,
    java_cfg: &JavaSettingsConfig,
    required_major: u32,
) -> Result<JavaInstallation> {
    if let Some(explicit) = instance.java_path.as_deref() {
        let java = inspect_java_executable(explicit).ok_or_else(|| CoreError::InvalidJavaPath {
            path: explicit.to_path_buf(),
        })?;
        java.ensure_compatible_with(required_major)?;
        return Ok(java);
    }
    if !java_cfg.auto_select
        && let Some(selected) = java_cfg.selected_java_path.as_deref()
    {
        let java = inspect_java_executable(selected).ok_or_else(|| CoreError::InvalidJavaPath {
            path: selected.to_path_buf(),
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

#[cfg(test)]
#[path = "../../tests/unit/launch/prepare.rs"]
mod tests;
