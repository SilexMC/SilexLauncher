//! Java 版本字符串、`release` 文件与 `java -version` 输出解析工具。

use std::path::Path;
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::java::model::{JavaArch, JavaInstallation};

/// Windows 平台禁止弹出控制台黑窗的进程创建标志（`CREATE_NO_WINDOW`）。
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 从 `release` 文件或 `java -version` 输出中解析出的 Java 版本元数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaReleaseInfo {
    /// 原始版本字符串（例如 `"21.0.4"` 或 `"1.8.0_402"`）。
    pub raw_version: String,
    /// 解析后的主版本号（例如 `8`、`17`、`21`）。
    pub major_version: u32,
    /// 发行商名称（例如 `"Eclipse Adoptium"`、`"Microsoft"`）。
    pub vendor: Option<String>,
    /// 运行时架构。
    pub arch: JavaArch,
}

/// 从 `JAVA_VERSION` 或 `java -version` 版本字符串中提取主版本号。
///
/// 兼容旧版 `"1.8.0_402"`（返回 `8`）与新版 `"17.0.12"` / `"21"` / `"21.0.4+7"`（返回 `17` / `21`）。
pub fn parse_java_major_version(raw: &str) -> Option<u32> {
    let cleaned = raw.trim().trim_matches('"');
    let mut parts = cleaned.split(['.', '_', '-', '+']);
    let first = parts.next()?.parse::<u32>().ok()?;
    if first == 1 {
        parts.next()?.parse::<u32>().ok()
    } else {
        Some(first)
    }
}

/// 解析 `<java_home>/release` 文件内容，提取版本、架构与发行商信息。
pub fn parse_release_file_content(content: &str) -> Option<JavaReleaseInfo> {
    let mut raw_version: Option<String> = None;
    let mut vendor: Option<String> = None;
    let mut arch = JavaArch::Unknown;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, value)) = trimmed.split_once('=') else {
            continue;
        };
        let cleaned_value = value.trim().trim_matches('"').trim();
        if cleaned_value.is_empty() {
            continue;
        }
        match key.trim() {
            "JAVA_VERSION" => raw_version = Some(cleaned_value.to_owned()),
            "OS_ARCH" => arch = parse_arch_token(cleaned_value),
            "IMPLEMENTOR" => vendor = Some(cleaned_value.to_owned()),
            _ => {}
        }
    }

    let raw_version = raw_version?;
    let major_version = parse_java_major_version(&raw_version)?;
    Some(JavaReleaseInfo {
        raw_version,
        major_version,
        vendor,
        arch,
    })
}

/// 解析 `java -version` 标准输出/错误输出，提取版本、架构与发行商信息。
pub fn parse_java_version_output(output: &str) -> Option<JavaReleaseInfo> {
    let raw_version = extract_quoted_version(output)?;
    let major_version = parse_java_major_version(&raw_version)?;
    let lower = output.to_ascii_lowercase();
    let arch = detect_arch_from_version_output(&lower);
    let vendor = detect_vendor_from_version_output(&lower);

    Some(JavaReleaseInfo {
        raw_version,
        major_version,
        vendor,
        arch,
    })
}

/// 检查给定的 Java 可执行文件并提取安装信息。
///
/// 优先读取 `<java_home>/release` 零开销解析；若文件不存在或解析失败，
/// 则回退执行 `java -version`（Windows 下附带 `CREATE_NO_WINDOW` 避免黑窗闪烁）。
pub fn inspect_java_executable(executable: &Path) -> Option<JavaInstallation> {
    if !executable.is_file() {
        return None;
    }

    let release_info = try_read_release_file(executable)
        .or_else(|| try_inspect_via_version_command(executable))?;

    Some(JavaInstallation {
        executable: executable.to_path_buf(),
        raw_version: release_info.raw_version,
        major_version: release_info.major_version,
        vendor: release_info.vendor,
        arch: release_info.arch,
    })
}

/// 将 `release` 文件中的 `OS_ARCH` 字段映射为标准架构枚举。
fn parse_arch_token(token: &str) -> JavaArch {
    match token.trim().to_ascii_lowercase().as_str() {
        "amd64" | "x86_64" | "x64" => JavaArch::X64,
        "aarch64" | "arm64" => JavaArch::Arm64,
        "i386" | "i586" | "i686" | "x86" => JavaArch::X86,
        _ => JavaArch::Unknown,
    }
}

/// 从 `java -version` 文本中提取双引号包裹的版本号。
fn extract_quoted_version(output: &str) -> Option<String> {
    for line in output.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(idx) = lower.find("version")
            && let Some(candidate) = first_quoted_segment(&line[idx..])
            && parse_java_major_version(candidate).is_some()
        {
            return Some(candidate.to_owned());
        }
    }

    for line in output.lines() {
        if let Some(candidate) = first_quoted_segment(line)
            && parse_java_major_version(candidate).is_some()
        {
            return Some(candidate.to_owned());
        }
    }

    None
}

/// 提取字符串中第一对双引号之间的非空文本。
fn first_quoted_segment(text: &str) -> Option<&str> {
    let (_, after_open) = text.split_once('"')?;
    let (quoted, _) = after_open.split_once('"')?;
    let trimmed = quoted.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// 根据 `java -version` 的小写文本识别架构关键词。
fn detect_arch_from_version_output(lower: &str) -> JavaArch {
    if lower.contains("aarch64") || lower.contains("arm64") {
        JavaArch::Arm64
    } else if lower.contains("64-bit") || lower.contains("amd64") || lower.contains("x86_64") {
        JavaArch::X64
    } else if lower.contains("32-bit")
        || lower.contains("x86")
        || lower.contains("i386")
        || lower.contains("i586")
        || lower.contains("i686")
    {
        JavaArch::X86
    } else {
        JavaArch::Unknown
    }
}

/// 根据 `java -version` 的小写文本匹配常见发行商关键词。
fn detect_vendor_from_version_output(lower: &str) -> Option<String> {
    let vendor = if lower.contains("temurin")
        || lower.contains("adoptium")
        || lower.contains("adoptopenjdk")
    {
        "Eclipse Adoptium"
    } else if lower.contains("microsoft") {
        "Microsoft"
    } else if lower.contains("zulu") || lower.contains("azul") {
        "Azul Systems"
    } else if lower.contains("corretto") || lower.contains("amazon") {
        "Amazon"
    } else if lower.contains("liberica") || lower.contains("bellsoft") {
        "BellSoft"
    } else if lower.contains("graalvm") {
        "GraalVM"
    } else if lower.contains("jetbrains") {
        "JetBrains"
    } else if lower.contains("sapmachine") {
        "SAP"
    } else if lower.contains("dragonwell") || lower.contains("alibaba") {
        "Alibaba"
    } else if lower.contains("kona") || lower.contains("tencent") {
        "Tencent"
    } else if lower.contains("oracle") || lower.contains("java(tm)") {
        "Oracle"
    } else if lower.contains("openjdk") {
        "OpenJDK"
    } else {
        return None;
    };

    Some(vendor.to_owned())
}

/// 尝试读取 `<java_home>/release` 文件并解析版本元数据。
fn try_read_release_file(executable: &Path) -> Option<JavaReleaseInfo> {
    let release_path = executable.parent()?.parent()?.join("release");
    if !release_path.is_file() {
        return None;
    }
    let content = std::fs::read_to_string(release_path).ok()?;
    parse_release_file_content(&content)
}

/// 回退执行 `java -version` 并合并标准输出与标准错误流进行解析。
fn try_inspect_via_version_command(executable: &Path) -> Option<JavaReleaseInfo> {
    let mut cmd = Command::new(executable);
    cmd.arg("-version");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd.output().ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{stdout}\n{stderr}");
    parse_java_version_output(&combined)
}
