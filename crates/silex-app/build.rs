//! `silex-app` 构建脚本：
//! - 跨平台注入编译期元数据环境变量（`SILEX_GIT_HASH`、`SILEX_BUILD_TARGET`、`SILEX_BUILD_PROFILE`）；
//! - Windows 平台零依赖调用 Windows SDK `rc.exe`，将应用图标（`ICON`）、版本信息（`VERSIONINFO`）
//!   与应用清单（`RT_MANIFEST`：PerMonitorV2 / 长路径 / UTF-8 / asInvoker）编入 `silex-app.exe`。

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icons/silex-logo.ico");
    println!("cargo:rerun-if-changed=../../packaging/windows/silex-app.manifest");

    emit_build_metadata();

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_windows_resources();
    }
}

/// 注入跨平台编译期构建元数据环境变量，供界面“关于”页与诊断日志使用。
fn emit_build_metadata() {
    if let Ok(manifest_dir) = env::var("CARGO_MANIFEST_DIR") {
        let git_head = PathBuf::from(&manifest_dir)
            .join("..")
            .join("..")
            .join(".git")
            .join("HEAD");
        if git_head.is_file() {
            println!("cargo:rerun-if-changed={}", git_head.display());
        }
    }

    let git_hash = Command::new("git")
        .args(["rev-parse", "--short=8", "HEAD"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_owned());

    let target = env::var("TARGET").unwrap_or_else(|_| "unknown".to_owned());
    let profile = env::var("PROFILE").unwrap_or_else(|_| "unknown".to_owned());

    println!("cargo:rustc-env=SILEX_GIT_HASH={git_hash}");
    println!("cargo:rustc-env=SILEX_BUILD_TARGET={target}");
    println!("cargo:rustc-env=SILEX_BUILD_PROFILE={profile}");
}

/// 在 Windows 平台编译并链接图标、版本信息（`VERSIONINFO`）与应用清单（`RT_MANIFEST`）。
fn embed_windows_resources() {
    let manifest_dir = match env::var("CARGO_MANIFEST_DIR") {
        Ok(dir) => PathBuf::from(dir),
        Err(_) => return,
    };
    let out_dir = match env::var("OUT_DIR") {
        Ok(dir) => PathBuf::from(dir),
        Err(_) => return,
    };

    let Some(rc_exe) = find_rc_exe() else {
        println!("cargo:warning=Windows SDK rc.exe not found; skipping Windows resource embedding");
        return;
    };

    let ico_path = manifest_dir
        .join("assets")
        .join("icons")
        .join("silex-logo.ico");
    let app_manifest_path = manifest_dir
        .join("..")
        .join("..")
        .join("packaging")
        .join("windows")
        .join("silex-app.manifest");

    let mut rc_content = String::new();

    if ico_path.is_file() {
        let escaped_ico = escape_rc_path(&ico_path);
        rc_content.push_str(&format!("1 ICON \"{escaped_ico}\"\r\n"));
    } else {
        println!("cargo:warning=silex-logo.ico not found; skipping Windows icon embedding");
    }

    if app_manifest_path.is_file() {
        let escaped_manifest = escape_rc_path(&app_manifest_path);
        // 资源类型 24 为 RT_MANIFEST，ID 1 为可执行程序主清单（CREATEPROCESS_MANIFEST_RESOURCE_ID）
        rc_content.push_str(&format!("1 24 \"{escaped_manifest}\"\r\n"));
    } else {
        println!(
            "cargo:warning=packaging/windows/silex-app.manifest not found; skipping Windows manifest embedding"
        );
    }

    rc_content.push_str(&build_version_info_rc());

    let rc_path = out_dir.join("silex-app.rc");
    let res_path = out_dir.join("silex-app.res");

    if fs::write(&rc_path, rc_content).is_err() {
        println!("cargo:warning=failed to write generated silex-app.rc");
        return;
    }

    let status = Command::new(&rc_exe)
        .arg("/nologo")
        .arg("/c65001")
        .arg("/fo")
        .arg(&res_path)
        .arg(&rc_path)
        .status();

    if let Ok(st) = status
        && st.success()
        && res_path.is_file()
    {
        println!("cargo:rustc-link-arg-bin=silex-app={}", res_path.display());
    } else {
        println!("cargo:warning=rc.exe failed to compile silex-app.rc");
    }
}

/// 生成 Windows `VERSIONINFO` 资源脚本片段，自动同步 `Cargo.toml` 版本号。
fn build_version_info_rc() -> String {
    let major = parse_u16_env("CARGO_PKG_VERSION_MAJOR");
    let minor = parse_u16_env("CARGO_PKG_VERSION_MINOR");
    let patch = parse_u16_env("CARGO_PKG_VERSION_PATCH");
    let version_str = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_owned());
    let escaped_ver = escape_rc_string(&version_str);

    format!(
        "\r\n\
1 VERSIONINFO\r\n\
FILEVERSION {major},{minor},{patch},0\r\n\
PRODUCTVERSION {major},{minor},{patch},0\r\n\
FILEFLAGSMASK 0x3fL\r\n\
FILEFLAGS 0x0L\r\n\
FILEOS 0x40004L\r\n\
FILETYPE 0x1L\r\n\
FILESUBTYPE 0x0L\r\n\
BEGIN\r\n\
    BLOCK \"StringFileInfo\"\r\n\
    BEGIN\r\n\
        BLOCK \"040904b0\"\r\n\
        BEGIN\r\n\
            VALUE \"CompanyName\", \"SilexMC\"\r\n\
            VALUE \"FileDescription\", \"SilexLauncher - Minecraft Desktop Launcher\"\r\n\
            VALUE \"FileVersion\", \"{escaped_ver}\"\r\n\
            VALUE \"InternalName\", \"silex-app\"\r\n\
            VALUE \"LegalCopyright\", \"Copyright (c) 2026 SilexMC. MIT License.\"\r\n\
            VALUE \"OriginalFilename\", \"SilexLauncher.exe\"\r\n\
            VALUE \"ProductName\", \"SilexLauncher\"\r\n\
            VALUE \"ProductVersion\", \"{escaped_ver}\"\r\n\
        END\r\n\
    END\r\n\
    BLOCK \"VarFileInfo\"\r\n\
    BEGIN\r\n\
        VALUE \"Translation\", 0x0409, 1200\r\n\
    END\r\n\
END\r\n"
    )
}

fn parse_u16_env(key: &str) -> u16 {
    env::var(key)
        .ok()
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(0)
}

fn escape_rc_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\"\"")
}

fn escape_rc_string(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\"\"")
}

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => "x64",
    };

    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let entries = fs::read_dir(kits_bin).ok()?;
    let mut versions: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    versions.reverse();

    for ver_dir in versions {
        let candidate = ver_dir.join(arch).join("rc.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}
