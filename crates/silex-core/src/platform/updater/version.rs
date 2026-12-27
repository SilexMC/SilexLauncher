//! SemVer 2.0.0 版本号解析与大小比较。
//!
//! 支持常见 GitHub Release Tag 写法（如 `v0.1.0`、`0.2.0-alpha.1`、`v1.0.0-rc.2+build.5`），
//! 并严格遵循 SemVer 2.0.0 优先级规则（正式版高于同主次修订号的预发布版）。

use std::cmp::Ordering;
use std::fmt;

/// 预发布标识分段（纯数字按数值比较，其余按 ASCII 字典序比较）。
#[derive(Debug, Clone, PartialEq, Eq)]
enum PrereleaseIdent {
    Numeric(u64),
    AlphaNumeric(String),
}

impl Ord for PrereleaseIdent {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            // SemVer 2.0.0 §11.4.3：纯数字标识优先级低于包含字母或连字符的标识。
            (Self::Numeric(_), Self::AlphaNumeric(_)) => Ordering::Less,
            (Self::AlphaNumeric(_), Self::Numeric(_)) => Ordering::Greater,
            (Self::AlphaNumeric(a), Self::AlphaNumeric(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PrereleaseIdent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// 语义化版本号（SemVer 2.0.0）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVer {
    /// 主版本号。
    pub major: u64,
    /// 次版本号。
    pub minor: u64,
    /// 修订号。
    pub patch: u64,
    /// 可选预发布分段列表；为空表示正式稳定版。
    prerelease: Vec<PrereleaseIdent>,
}

impl SemVer {
    /// 解析版本号字符串，自动忽略前后空白、`v`/`V` 前缀及 `+build` 构建元数据。
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let stripped = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);

        // 剥离构建元数据（`+...` 不参与版本优先级比较）。
        let without_build = stripped.split_once('+').map_or(stripped, |(left, _)| left);
        let (core, pre_str) = match without_build.split_once('-') {
            Some((left, right)) => (left, Some(right)),
            None => (without_build, None),
        };

        let mut parts = core.split('.');
        let major = parts.next()?.parse::<u64>().ok()?;
        let minor = parts.next()?.parse::<u64>().ok()?;
        let patch = match parts.next() {
            Some(p) => p.parse::<u64>().ok()?,
            None => 0,
        };
        if parts.next().is_some() {
            return None;
        }

        let mut prerelease = Vec::new();
        if let Some(pre) = pre_str {
            if pre.is_empty() {
                return None;
            }
            for ident in pre.split('.') {
                if ident.is_empty() {
                    return None;
                }
                if ident.bytes().all(|b| b.is_ascii_digit()) {
                    let num = ident.parse::<u64>().ok()?;
                    prerelease.push(PrereleaseIdent::Numeric(num));
                } else {
                    prerelease.push(PrereleaseIdent::AlphaNumeric(ident.to_owned()));
                }
            }
        }

        Some(Self {
            major,
            minor,
            patch,
            prerelease,
        })
    }

    /// 返回当前版本号是否属于预发布版本（包含 `-alpha` / `-beta` / `-rc` 等后缀）。
    pub fn is_prerelease(&self) -> bool {
        !self.prerelease.is_empty()
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then_with(|| self.minor.cmp(&other.minor))
            .then_with(|| self.patch.cmp(&other.patch))
            .then_with(
                || match (self.prerelease.is_empty(), other.prerelease.is_empty()) {
                    (true, true) => Ordering::Equal,
                    // SemVer 2.0.0 §11.3：正式版高于同主次修订号的预发布版。
                    (true, false) => Ordering::Greater,
                    (false, true) => Ordering::Less,
                    (false, false) => self.prerelease.cmp(&other.prerelease),
                },
            )
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.prerelease.is_empty() {
            write!(f, "-")?;
            for (idx, ident) in self.prerelease.iter().enumerate() {
                if idx > 0 {
                    write!(f, ".")?;
                }
                match ident {
                    PrereleaseIdent::Numeric(n) => write!(f, "{n}")?,
                    PrereleaseIdent::AlphaNumeric(s) => write!(f, "{s}")?,
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::SemVer;

    #[test]
    fn parses_standard_and_prefixed_versions() {
        let a = SemVer::parse("v0.1.0-alpha.0").unwrap();
        assert_eq!(a.major, 0);
        assert_eq!(a.minor, 1);
        assert_eq!(a.patch, 0);
        assert!(a.is_prerelease());
        assert_eq!(a.to_string(), "0.1.0-alpha.0");

        let b = SemVer::parse("V1.2.3+20261227").unwrap();
        assert!(!b.is_prerelease());
        assert_eq!(b.to_string(), "1.2.3");

        assert!(SemVer::parse("invalid").is_none());
        assert!(SemVer::parse("1.2.3-").is_none());
        assert!(SemVer::parse("1.2.3-alpha..1").is_none());
    }

    #[test]
    fn compares_semver_precedence_correctly() {
        let order = [
            "0.1.0-alpha.0",
            "0.1.0-alpha.1",
            "0.1.0-alpha.2",
            "0.1.0-alpha.10",
            "0.1.0-beta.1",
            "0.1.0-rc.1",
            "0.1.0",
            "0.1.1",
            "0.2.0-alpha.0",
            "0.2.0",
            "1.0.0",
        ];

        for pair in order.windows(2) {
            let left = SemVer::parse(pair[0]).unwrap();
            let right = SemVer::parse(pair[1]).unwrap();
            assert!(left < right, "expected {} < {} to hold", pair[0], pair[1]);
        }
    }
}
