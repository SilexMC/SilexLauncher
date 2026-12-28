//! Mojang `<version>.json` 中的 `rules`（操作系统、架构、系统版本与特性开关）判定引擎。

use std::collections::BTreeMap;

use super::pattern;

use serde::{Deserialize, Serialize};

/// 规则匹配动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleAction {
    /// 允许当前条目生效。
    Allow,
    /// 禁止当前条目生效。
    Disallow,
}

/// Mojang 规范中的操作系统名称。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OsName {
    /// Windows 平台（`windows`）。
    Windows,
    /// macOS 平台（`osx` / `macos`）。
    Osx,
    /// Linux 平台（`linux`）。
    Linux,
}

impl OsName {
    /// 返回当前编译目标对应的操作系统枚举。
    pub fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::Osx
        } else {
            Self::Linux
        }
    }

    /// 返回 Mojang 元数据中使用的标准平台键名（`windows` / `osx` / `linux`）。
    pub fn as_mojang_str(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Osx => "osx",
            Self::Linux => "linux",
        }
    }

    /// 判断规则中的 `os.name` 字符串是否匹配当前操作系统。
    pub fn matches_str(self, raw: &str) -> bool {
        match self {
            Self::Windows => raw.eq_ignore_ascii_case("windows"),
            Self::Osx => raw.eq_ignore_ascii_case("osx") || raw.eq_ignore_ascii_case("macos"),
            Self::Linux => raw.eq_ignore_ascii_case("linux"),
        }
    }
}

/// Mojang 规范中的 CPU 架构类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OsArch {
    /// 32 位 x86 架构。
    X86,
    /// 64 位 x86_64 架构。
    X64,
    /// 64 位 ARM64 / aarch64 架构。
    Arm64,
}

impl OsArch {
    /// 返回当前编译目标对应的 CPU 架构枚举。
    pub fn current() -> Self {
        if cfg!(target_arch = "x86") {
            Self::X86
        } else if cfg!(target_arch = "aarch64") {
            Self::Arm64
        } else {
            Self::X64
        }
    }

    /// 判断规则中的 `os.arch` 字符串是否匹配当前 CPU 架构。
    pub fn matches_str(self, raw: &str) -> bool {
        match self {
            Self::X86 => {
                raw.eq_ignore_ascii_case("x86")
                    || raw.eq_ignore_ascii_case("i386")
                    || raw.eq_ignore_ascii_case("i686")
            }
            Self::X64 => {
                raw.eq_ignore_ascii_case("x64")
                    || raw.eq_ignore_ascii_case("x86_64")
                    || raw.eq_ignore_ascii_case("amd64")
            }
            Self::Arm64 => raw.eq_ignore_ascii_case("arm64") || raw.eq_ignore_ascii_case("aarch64"),
        }
    }

    /// 返回旧版 `natives` 映射中 `${arch}` 占位符对应的位数标识（`"32"` 或 `"64"`）。
    pub fn natives_arch_token(self) -> &'static str {
        match self {
            Self::X86 => "32",
            Self::X64 | Self::Arm64 => "64",
        }
    }
}

/// 规则中的操作系统限定条件。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RuleOs {
    /// 操作系统名称（如 `windows`、`osx`、`linux`）。
    #[serde(default)]
    pub name: Option<String>,
    /// 操作系统版本匹配表达式（如 `^10\.`）。
    #[serde(default)]
    pub version: Option<String>,
    /// CPU 架构名称（如 `x86`、`x64`、`arm64`）。
    #[serde(default)]
    pub arch: Option<String>,
}

/// 单条 Mojang 规则定义。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    /// 命中规则后的动作。
    pub action: RuleAction,
    /// 可选的操作系统与架构匹配条件。
    #[serde(default)]
    pub os: Option<RuleOs>,
    /// 可选的特性开关条件（如 `is_demo_user`、`has_custom_resolution`）。
    #[serde(default)]
    pub features: BTreeMap<String, bool>,
}

/// 规则评估上下文（描述目标运行平台与启用的特性开关）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleContext {
    /// 目标操作系统。
    pub os_name: OsName,
    /// 目标 CPU 架构。
    pub os_arch: OsArch,
    /// 可选的操作系统版本字符串（如 `"10.0.22631"`）。
    pub os_version: Option<String>,
    /// 当前启用的特性开关集合。
    pub features: BTreeMap<String, bool>,
}

impl RuleContext {
    /// 构建当前宿主机平台对应的默认规则上下文（自动探测操作系统版本号，失败时保持 `None`）。
    pub fn current() -> Self {
        Self {
            os_name: OsName::current(),
            os_arch: OsArch::current(),
            os_version: detect_os_version(),
            features: BTreeMap::new(),
        }
    }

    /// 为指定平台与架构构建规则上下文（便于跨平台解析与单元测试）。
    pub fn for_platform(os_name: OsName, os_arch: OsArch) -> Self {
        Self {
            os_name,
            os_arch,
            os_version: None,
            features: BTreeMap::new(),
        }
    }

    /// 附加操作系统版本字符串。
    pub fn with_os_version(mut self, version: impl Into<String>) -> Self {
        self.os_version = Some(version.into());
        self
    }

    /// 设置单个特性开关值。
    pub fn with_feature(mut self, key: impl Into<String>, enabled: bool) -> Self {
        self.features.insert(key.into(), enabled);
        self
    }
}

impl Rule {
    /// 判断单条规则是否命中给定上下文。
    pub fn matches(&self, ctx: &RuleContext) -> bool {
        if let Some(os) = &self.os {
            if os
                .name
                .as_deref()
                .is_some_and(|n| !ctx.os_name.matches_str(n))
            {
                return false;
            }
            if os
                .arch
                .as_deref()
                .is_some_and(|a| !ctx.os_arch.matches_str(a))
            {
                return false;
            }
            if let Some(pattern) = &os.version {
                let Some(actual) = ctx.os_version.as_deref() else {
                    return false;
                };
                if !pattern::matches_os_version_pattern(actual, pattern) {
                    return false;
                }
            }
        }

        self.features.iter().all(|(feature, expected)| {
            ctx.features.get(feature).copied().unwrap_or(false) == *expected
        })
    }
}

/// 按 Mojang 规范评估规则列表：空列表默认允许；非空列表从 `false` 起顺序覆盖。
pub fn evaluate_rules(rules: &[Rule], ctx: &RuleContext) -> bool {
    if rules.is_empty() {
        return true;
    }

    let mut allowed = false;
    for rule in rules {
        if rule.matches(ctx) {
            allowed = rule.action == RuleAction::Allow;
        }
    }
    allowed
}

/// 安全探测当前 Windows 主机的操作系统版本号（优先 `major.minor.build`，回退 `CurrentVersion`）。
#[cfg(target_os = "windows")]
fn detect_os_version() -> Option<String> {
    use winreg::RegKey;
    use winreg::enums::HKEY_LOCAL_MACHINE;

    let key = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion")
        .ok()?;
    let major: Option<u32> = key.get_value("CurrentMajorVersionNumber").ok();
    let minor: Option<u32> = key.get_value("CurrentMinorVersionNumber").ok();
    let build: Option<String> = key.get_value("CurrentBuildNumber").ok();

    if let (Some(maj), Some(min), Some(bld)) = (major, minor, build) {
        let trimmed = bld.trim();
        if !trimmed.is_empty() {
            return Some(format!("{maj}.{min}.{trimmed}"));
        }
    }

    key.get_value::<String, _>("CurrentVersion")
        .ok()
        .map(|val| val.trim().to_owned())
        .filter(|val| !val.is_empty())
}

/// 安全探测当前 macOS 主机的产品版本号。
#[cfg(target_os = "macos")]
fn detect_os_version() -> Option<String> {
    let output = std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// 安全探测当前 Linux 主机的内核版本字符串。
#[cfg(target_os = "linux")]
fn detect_os_version() -> Option<String> {
    let text = std::fs::read_to_string("/proc/sys/kernel/osrelease").ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// 其他目标平台默认返回 `None`。
#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn detect_os_version() -> Option<String> {
    None
}
