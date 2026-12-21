//! Mojang `<version>.json` 中的 `rules`（操作系统、架构、系统版本与特性开关）判定引擎。

use std::collections::BTreeMap;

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
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(target_os = "macos")]
        {
            Self::Osx
        }
        #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
        {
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
        #[cfg(target_arch = "x86")]
        {
            Self::X86
        }
        #[cfg(target_arch = "aarch64")]
        {
            Self::Arm64
        }
        #[cfg(all(not(target_arch = "x86"), not(target_arch = "aarch64")))]
        {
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
    /// 构建当前宿主机平台对应的默认规则上下文。
    pub fn current() -> Self {
        Self::for_platform(OsName::current(), OsArch::current())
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
            if let Some(name) = &os.name
                && !ctx.os_name.matches_str(name)
            {
                return false;
            }
            if let Some(arch) = &os.arch
                && !ctx.os_arch.matches_str(arch)
            {
                return false;
            }
            if let Some(pattern) = &os.version {
                let Some(actual_version) = ctx.os_version.as_deref() else {
                    return false;
                };
                if !matches_os_version_pattern(actual_version, pattern) {
                    return false;
                }
            }
        }

        for (feature, expected) in &self.features {
            let actual = ctx.features.get(feature).copied().unwrap_or(false);
            if actual != *expected {
                return false;
            }
        }

        true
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

/// 轻量级 `os.version` 表达式匹配器，支持 Mojang 常见的 `^`、`$`、`\.` 与 `\d` 语法。
fn matches_os_version_pattern(version: &str, pattern: &str) -> bool {
    let anchored_start = pattern.starts_with('^');
    let body = pattern.strip_prefix('^').unwrap_or(pattern);
    let anchored_end = body.ends_with('$');
    let core = body.strip_suffix('$').unwrap_or(body);

    let tokens = parse_pattern_tokens(core);
    let bytes = version.as_bytes();

    if anchored_start {
        match_tokens_at(bytes, 0, &tokens, anchored_end)
    } else {
        (0..=bytes.len()).any(|start| match_tokens_at(bytes, start, &tokens, anchored_end))
    }
}

/// 轻量版本模式原子。
#[derive(Debug, Clone, Copy)]
enum PatternToken {
    Literal(u8),
    Digit,
    Any,
}

fn parse_pattern_tokens(raw: &str) -> Vec<PatternToken> {
    let mut tokens = Vec::with_capacity(raw.len());
    let mut iter = raw.bytes();
    while let Some(b) = iter.next() {
        if b == b'\\' {
            match iter.next() {
                Some(b'd') => tokens.push(PatternToken::Digit),
                Some(escaped) => tokens.push(PatternToken::Literal(escaped)),
                None => tokens.push(PatternToken::Literal(b'\\')),
            }
        } else if b == b'.' {
            tokens.push(PatternToken::Any);
        } else {
            tokens.push(PatternToken::Literal(b));
        }
    }
    tokens
}

fn match_tokens_at(bytes: &[u8], start: usize, tokens: &[PatternToken], require_end: bool) -> bool {
    let end = start + tokens.len();
    if end > bytes.len() {
        return false;
    }
    if require_end && end != bytes.len() {
        return false;
    }
    for (idx, token) in tokens.iter().enumerate() {
        let ch = bytes[start + idx];
        let ok = match token {
            PatternToken::Literal(expected) => ch == *expected,
            PatternToken::Digit => ch.is_ascii_digit(),
            PatternToken::Any => true,
        };
        if !ok {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_rules_allow_by_default() {
        let ctx = RuleContext::for_platform(OsName::Windows, OsArch::X64);
        assert!(evaluate_rules(&[], &ctx));
    }

    #[test]
    fn allow_all_then_disallow_osx_works_across_platforms() {
        let rules = vec![
            Rule {
                action: RuleAction::Allow,
                os: None,
                features: BTreeMap::new(),
            },
            Rule {
                action: RuleAction::Disallow,
                os: Some(RuleOs {
                    name: Some("osx".to_owned()),
                    version: None,
                    arch: None,
                }),
                features: BTreeMap::new(),
            },
        ];

        assert!(evaluate_rules(
            &rules,
            &RuleContext::for_platform(OsName::Windows, OsArch::X64)
        ));
        assert!(evaluate_rules(
            &rules,
            &RuleContext::for_platform(OsName::Linux, OsArch::X64)
        ));
        assert!(!evaluate_rules(
            &rules,
            &RuleContext::for_platform(OsName::Osx, OsArch::Arm64)
        ));
    }

    #[test]
    fn matches_arch_os_version_and_features() {
        let win10_rule = vec![Rule {
            action: RuleAction::Allow,
            os: Some(RuleOs {
                name: Some("windows".to_owned()),
                version: Some(r"^10\.".to_owned()),
                arch: Some("x64".to_owned()),
            }),
            features: BTreeMap::new(),
        }];

        let win10_x64 =
            RuleContext::for_platform(OsName::Windows, OsArch::X64).with_os_version("10.0.22631");
        let win10_arm =
            RuleContext::for_platform(OsName::Windows, OsArch::Arm64).with_os_version("10.0.22631");
        let win_no_ver = RuleContext::for_platform(OsName::Windows, OsArch::X64);

        assert!(evaluate_rules(&win10_rule, &win10_x64));
        assert!(!evaluate_rules(&win10_rule, &win10_arm));
        assert!(!evaluate_rules(&win10_rule, &win_no_ver));

        let mut features = BTreeMap::new();
        features.insert("has_custom_resolution".to_owned(), true);
        let feature_rule = vec![Rule {
            action: RuleAction::Allow,
            os: None,
            features,
        }];
        assert!(!evaluate_rules(&feature_rule, &win10_x64));
        assert!(evaluate_rules(
            &feature_rule,
            &win10_x64.with_feature("has_custom_resolution", true)
        ));
    }
}
