//! Minecraft 版本语言码大小写规范判定（1.10 及以前为 `zh_CN`，1.11+ 为 `zh_cn`）。

/// 判断给定 Minecraft 版本号是否使用老版（1.10 及以前）混合大小写语言码（如 `zh_CN`、`en_US`）。
///
/// 自 1.11 快照 `16w32a`（资源包 `pack_format` 升至 3）起，Minecraft 要求语言文件与
/// `options.txt` 中的 `lang:` 字段全部使用小写形式（如 `zh_cn`、`en_us`）。
pub fn version_uses_legacy_lang_code(version_id: &str) -> bool {
    let trimmed = version_id.trim();
    if trimmed.is_empty() {
        return false;
    }

    // 远古版本前缀（Classic / Indev / Infdev / Alpha / Beta / Pre-Classic）
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("rd-")
        || lower.starts_with("c0.")
        || lower.starts_with("inf-")
        || lower.starts_with("in-")
        || lower.starts_with("a1.")
        || lower.starts_with("b1.")
    {
        return true;
    }

    // 快照格式：YYwWWx（自 16w32a 起切换为全小写语言码）
    if let Some((yy_str, rest)) = trimmed.split_once('w')
        && yy_str.len() == 2
        && yy_str.bytes().all(|b| b.is_ascii_digit())
    {
        let ww_prefix: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let (Ok(yy), Ok(ww)) = (yy_str.parse::<u32>(), ww_prefix.parse::<u32>()) {
            return yy < 16 || (yy == 16 && ww < 32);
        }
    }

    // 正式版 / 预发布版 / RC / Mod Loader 后缀：取 `-` 或 `_` 前主干版本号
    let base = trimmed.split(['-', '_']).next().unwrap_or(trimmed);
    let mut parts = base.split('.');
    let Some(major_str) = parts.next() else {
        return false;
    };
    let Ok(major) = major_str.parse::<u32>() else {
        return false;
    };
    if major == 0 {
        return true;
    }
    if major >= 2 {
        return false;
    }
    let Some(minor_str) = parts.next() else {
        // 如 "1" 或无法解析次版本号时，保守按新版处理
        return false;
    };
    let minor_digits: String = minor_str.chars().take_while(char::is_ascii_digit).collect();
    let Ok(minor) = minor_digits.parse::<u32>() else {
        return false;
    };
    minor <= 10
}

/// 按目标 Minecraft 版本的语言码规范格式化 `options.txt` 的 `lang` 值。
///
/// - 1.10 及以前：`zh_cn` -> `zh_CN`、`en_us` -> `en_US`
/// - 1.11 及以后：`zh_CN` -> `zh_cn`、`en_US` -> `en_us`
pub fn format_minecraft_lang_code(lang_code: &str, version_id: &str) -> String {
    let trimmed = lang_code.trim();
    if let Some((lang, region)) = trimmed.split_once(['_', '-']) {
        if version_uses_legacy_lang_code(version_id) {
            format!(
                "{}_{}",
                lang.to_ascii_lowercase(),
                region.to_ascii_uppercase()
            )
        } else {
            format!(
                "{}_{}",
                lang.to_ascii_lowercase(),
                region.to_ascii_lowercase()
            )
        }
    } else {
        trimmed.to_ascii_lowercase()
    }
}
