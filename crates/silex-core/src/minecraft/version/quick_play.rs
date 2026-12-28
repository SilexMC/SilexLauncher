//! Minecraft 版本号对 1.20+ QuickPlay 单人存档快捷启动的兼容性判定。

use super::model::{ArgumentEntry, ArgumentValue};

/// 判断给定 Minecraft 版本号是否支持 1.20+ QuickPlay（包括 `1.20+`、`26.1+` 与 `23w14a+` 快照）。
pub fn version_supports_quick_play(version_id: &str) -> bool {
    let trimmed = version_id.trim();
    if trimmed.is_empty() {
        return false;
    }

    // 快照格式：YYwWWx（自 23w14a 起引入 QuickPlay）
    if let Some((yy_str, rest)) = trimmed.split_once('w')
        && yy_str.len() == 2
        && yy_str.bytes().all(|b| b.is_ascii_digit())
    {
        let ww_prefix: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let (Ok(yy), Ok(ww)) = (yy_str.parse::<u32>(), ww_prefix.parse::<u32>()) {
            return yy > 23 || (yy == 23 && ww >= 14);
        }
    }

    // 正式版 / 预发布版 / RC：取 '-' 前主干版本号
    let base = trimmed.split('-').next().unwrap_or(trimmed);
    let mut parts = base.split('.');
    let Some(major_str) = parts.next() else {
        return false;
    };
    let Ok(major) = major_str.parse::<u32>() else {
        return false;
    };
    if major >= 2 {
        return true;
    }
    let minor = parts
        .next()
        .unwrap_or("")
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse::<u32>()
        .unwrap_or(0);
    major == 1 && minor >= 20
}

pub(super) fn entry_references_quick_play_singleplayer(entry: &ArgumentEntry) -> bool {
    match entry {
        ArgumentEntry::Simple(val) => val.contains("${quickPlaySingleplayer}"),
        ArgumentEntry::Conditional { rules, value } => {
            let has_feature = rules
                .iter()
                .any(|r| r.features.contains_key("is_quick_play_singleplayer"));
            let has_placeholder = match value {
                ArgumentValue::Single(s) => s.contains("${quickPlaySingleplayer}"),
                ArgumentValue::Multiple(list) => {
                    list.iter().any(|s| s.contains("${quickPlaySingleplayer}"))
                }
            };
            has_feature || has_placeholder
        }
    }
}
