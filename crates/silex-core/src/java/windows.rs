//! Windows 平台 Java 运行时候选路径扫描（注册表 + 常见安装目录）。

use std::path::{Path, PathBuf};

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};

/// 常见 Java 发行商的 Windows 注册表基础键路径。
const REGISTRY_BASES: &[&str] = &[
    r"SOFTWARE\JavaSoft\Java Runtime Environment",
    r"SOFTWARE\JavaSoft\Java Development Kit",
    r"SOFTWARE\JavaSoft\JDK",
    r"SOFTWARE\JavaSoft\JRE",
    r"SOFTWARE\Eclipse Adoptium\JDK",
    r"SOFTWARE\Eclipse Adoptium\JRE",
    r"SOFTWARE\AdoptOpenJDK\JDK",
    r"SOFTWARE\AdoptOpenJDK\JRE",
    r"SOFTWARE\Azul Systems\Zulu",
    r"SOFTWARE\Microsoft\JDK",
    r"SOFTWARE\BellSoft\Liberica",
    r"SOFTWARE\Amazon\Corretto",
];

/// Program Files 与本地安装目录下的常见 Java 发行商子目录名。
const VENDOR_SUBDIRS: &[&str] = &[
    "Java",
    "Eclipse Adoptium",
    "AdoptOpenJDK",
    "Microsoft",
    "Zulu",
    "BellSoft",
    "Amazon Corretto",
    "Corretto",
    "Temurin",
    "Semeru",
    "SapMachine",
    "JetBrains",
];

/// 收集 Windows 注册表与常见目录中的候选 `java.exe` 可执行文件路径。
pub(crate) fn collect_candidate_executables() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    collect_from_registry(&mut candidates);
    collect_from_common_dirs(&mut candidates);
    candidates
}

/// 扫描 `HKLM` 与 `HKCU` 下常见 Java 注册表路径。
fn collect_from_registry(candidates: &mut Vec<PathBuf>) {
    let roots = [
        RegKey::predef(HKEY_LOCAL_MACHINE),
        RegKey::predef(HKEY_CURRENT_USER),
    ];

    for root in &roots {
        for base_path in REGISTRY_BASES {
            let Ok(base_key) = root.open_subkey_with_flags(base_path, KEY_READ) else {
                continue;
            };
            collect_from_registry_base(&base_key, candidates);
        }
    }
}

/// 枚举单个注册表基础键下的版本子键，提取 `JavaHome`、`InstallationPath` 与 `hotspot\MSI\Path`。
fn collect_from_registry_base(base_key: &RegKey, candidates: &mut Vec<PathBuf>) {
    for subkey_name in base_key.enum_keys().flatten() {
        let Ok(subkey) = base_key.open_subkey_with_flags(&subkey_name, KEY_READ) else {
            continue;
        };

        for value_name in ["JavaHome", "InstallationPath"] {
            if let Ok(home) = subkey.get_value::<String, _>(value_name) {
                push_java_from_home(candidates, Path::new(home.trim()));
            }
        }

        for nested_path in [r"hotspot\MSI", r"openj9\MSI"] {
            if let Ok(msi_key) = subkey.open_subkey_with_flags(nested_path, KEY_READ)
                && let Ok(home) = msi_key.get_value::<String, _>("Path")
            {
                push_java_from_home(candidates, Path::new(home.trim()));
            }
        }
    }
}

/// 扫描 Program Files、用户目录 `.jdks` 与 Scoop 安装目录中的 Java。
fn collect_from_common_dirs(candidates: &mut Vec<PathBuf>) {
    for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(root) = std::env::var_os(env_key).map(PathBuf::from) {
            scan_vendor_root(&root, candidates);
        }
    }

    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        scan_vendor_root(&local_app_data.join("Programs"), candidates);
    }

    if let Some(user_profile) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        scan_java_home_container(&user_profile.join(".jdks"), candidates);
        scan_scoop_apps(&user_profile.join(".scoop").join("apps"), candidates);
        scan_scoop_apps(&user_profile.join("scoop").join("apps"), candidates);
    }

    if let Some(scoop_root) = std::env::var_os("SCOOP").map(PathBuf::from) {
        scan_scoop_apps(&scoop_root.join("apps"), candidates);
    }
}

/// 扫描根目录下所有已知发行商子目录。
fn scan_vendor_root(root: &Path, candidates: &mut Vec<PathBuf>) {
    if !root.is_dir() {
        return;
    }
    for vendor in VENDOR_SUBDIRS {
        scan_java_home_container(&root.join(vendor), candidates);
    }
}

/// 扫描容器目录（如 `Program Files\Java` 或 `.jdks`）下的每个一级子目录。
fn scan_java_home_container(container: &Path, candidates: &mut Vec<PathBuf>) {
    if !container.is_dir() {
        return;
    }
    push_java_from_home(candidates, container);
    let Ok(entries) = std::fs::read_dir(container) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            push_java_from_home(candidates, &path);
        }
    }
}

/// 扫描 Scoop `apps` 目录下的 `<app>\current\bin\java.exe`。
fn scan_scoop_apps(apps_dir: &Path, candidates: &mut Vec<PathBuf>) {
    if !apps_dir.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(apps_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let app_path = entry.path();
        if app_path.is_dir() {
            push_java_from_home(candidates, &app_path.join("current"));
        }
    }
}

/// 从给定的 Java 安装根目录定位并收集 `java.exe`（优先 `bin\java.exe`，其次 `jre\bin\java.exe`）。
fn push_java_from_home(candidates: &mut Vec<PathBuf>, home: &Path) {
    if home.as_os_str().is_empty() {
        return;
    }
    let bin_java = home.join("bin").join("java.exe");
    if bin_java.is_file() {
        candidates.push(bin_java);
        return;
    }
    let jre_java = home.join("jre").join("bin").join("java.exe");
    if jre_java.is_file() {
        candidates.push(jre_java);
        return;
    }
    let direct_java = home.join("java.exe");
    if direct_java.is_file() {
        candidates.push(direct_java);
    }
}
