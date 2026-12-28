//! 启动器桌面端多语言管理（基于 `rust-i18n` v4）。

/// 启动器支持的界面语言。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AppLocale {
    /// 简体中文（默认语言）。
    ZhCn,
    /// 繁体中文。
    ZhTw,
    /// 英文。
    EnUs,
    /// 日语。
    JaJp,
    /// 俄语。
    RuRu,
    /// 西班牙语。
    EsEs,
    /// 巴西葡萄牙语。
    PtBr,
}

impl AppLocale {
    /// 返回全部支持的界面语言（按设置页下拉顺序排列）。
    pub(crate) const fn all() -> &'static [Self] {
        &[
            Self::ZhCn,
            Self::ZhTw,
            Self::EnUs,
            Self::JaJp,
            Self::RuRu,
            Self::EsEs,
            Self::PtBr,
        ]
    }

    /// 返回与 `locales/*.yml` 文件名对应的语言代码。
    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::EnUs => "en-US",
            Self::JaJp => "ja-JP",
            Self::RuRu => "ru-RU",
            Self::EsEs => "es-ES",
            Self::PtBr => "pt-BR",
        }
    }

    /// 按持久化语言代码解析对应枚举，未知值返回 `None`。
    pub(crate) fn from_code(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "zh-cn" | "zh_cn" => Some(Self::ZhCn),
            "zh-tw" | "zh_tw" => Some(Self::ZhTw),
            "en-us" | "en_us" => Some(Self::EnUs),
            "ja-jp" | "ja_jp" => Some(Self::JaJp),
            "ru-ru" | "ru_ru" => Some(Self::RuRu),
            "es-es" | "es_es" => Some(Self::EsEs),
            "pt-br" | "pt_br" => Some(Self::PtBr),
            _ => None,
        }
    }

    /// 返回语言选择器中展示的原生语言名称。
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::ZhCn => "简体中文",
            Self::ZhTw => "繁體中文",
            Self::EnUs => "English",
            Self::JaJp => "日本語",
            Self::RuRu => "Русский",
            Self::EsEs => "Español",
            Self::PtBr => "Português (Brasil)",
        }
    }

    /// 返回 Minecraft `options.txt` 中 `lang:` 字段使用的语言代码。
    pub(crate) const fn minecraft_lang_code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh_cn",
            Self::ZhTw => "zh_tw",
            Self::EnUs => "en_us",
            Self::JaJp => "ja_jp",
            Self::RuRu => "ru_ru",
            Self::EsEs => "es_es",
            Self::PtBr => "pt_br",
        }
    }

    /// 在简体中文与英文之间切换（其他语言回退切换至英文）。
    #[allow(dead_code)]
    pub(crate) const fn toggled(self) -> Self {
        match self {
            Self::ZhCn => Self::EnUs,
            _ => Self::ZhCn,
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
            if lower.starts_with("zh-tw")
                || lower.starts_with("zh_tw")
                || lower.starts_with("zh-hk")
                || lower.starts_with("zh_hk")
                || lower.starts_with("zh-mo")
                || lower.starts_with("zh_mo")
                || lower.starts_with("zh-hant")
                || lower.starts_with("zh_hant")
            {
                return AppLocale::ZhTw;
            }
            if lower.starts_with("zh") {
                return AppLocale::ZhCn;
            }
            if lower.starts_with("ja") {
                return AppLocale::JaJp;
            }
            if lower.starts_with("ru") {
                return AppLocale::RuRu;
            }
            if lower.starts_with("es") {
                return AppLocale::EsEs;
            }
            if lower.starts_with("pt") {
                return AppLocale::PtBr;
            }
        }
    }
    AppLocale::ZhCn
}

/// 应用指定界面语言到全局 `rust-i18n` 状态。
pub(crate) fn apply_locale(locale: AppLocale) {
    rust_i18n::set_locale(locale.code());
}
