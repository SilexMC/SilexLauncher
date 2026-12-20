//! 启动器桌面端多语言管理（基于 `rust-i18n` v4）。

/// 启动器支持的界面语言。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AppLocale {
    /// 简体中文（默认语言）。
    ZhCn,
    /// 英文。
    EnUs,
}

impl AppLocale {
    /// 返回与 `locales/*.yml` 文件名对应的语言代码。
    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }

    /// 在简体中文与英文之间切换。
    pub(crate) const fn toggled(self) -> Self {
        match self {
            Self::ZhCn => Self::EnUs,
            Self::EnUs => Self::ZhCn,
        }
    }
}

/// 根据常见环境变量探测初始界面语言，默认回落至简体中文（`zh-CN`）。
pub(crate) fn detect_initial_locale() -> AppLocale {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(key) {
            let lower = value.to_ascii_lowercase();
            if lower.starts_with("en") {
                return AppLocale::EnUs;
            }
            if lower.starts_with("zh") {
                return AppLocale::ZhCn;
            }
        }
    }
    AppLocale::ZhCn
}

/// 应用指定界面语言到全局 `rust-i18n` 状态。
pub(crate) fn apply_locale(locale: AppLocale) {
    rust_i18n::set_locale(locale.code());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_toggle_switches_between_zh_and_en() {
        assert_eq!(AppLocale::ZhCn.code(), "zh-CN");
        assert_eq!(AppLocale::EnUs.code(), "en-US");
        assert_eq!(AppLocale::ZhCn.toggled(), AppLocale::EnUs);
        assert_eq!(AppLocale::EnUs.toggled(), AppLocale::ZhCn);
    }
}
