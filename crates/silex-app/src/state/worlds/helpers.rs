//! 单人世界存档展示辅助纯函数（游戏模式/难度 i18n 键与 UTC 日期/相对时间格式化）。

use std::time::{SystemTime, UNIX_EPOCH};

use rust_i18n::t;
use silex_core::instance::{WorldDifficulty, WorldGameMode};

/// 返回游戏模式对应的双语词条键。
pub(crate) fn world_game_mode_i18n_key(mode: WorldGameMode) -> &'static str {
    match mode {
        WorldGameMode::Survival => "versions.world_mode_survival",
        WorldGameMode::Creative => "versions.world_mode_creative",
        WorldGameMode::Adventure => "versions.world_mode_adventure",
        WorldGameMode::Spectator => "versions.world_mode_spectator",
        WorldGameMode::Unknown(_) => "versions.singleplayer",
    }
}

/// 返回可识别世界难度对应的双语词条键。
pub(crate) fn world_difficulty_i18n_key(diff: WorldDifficulty) -> Option<&'static str> {
    match diff {
        WorldDifficulty::Peaceful => Some("versions.world_diff_peaceful"),
        WorldDifficulty::Easy => Some("versions.world_diff_easy"),
        WorldDifficulty::Normal => Some("versions.world_diff_normal"),
        WorldDifficulty::Hard => Some("versions.world_diff_hard"),
        WorldDifficulty::Unknown(_) => None,
    }
}

/// 使用 Howard Hinnant `civil_from_days` 纯整数算法将 Unix 秒转为 UTC `YYYY-MM-DD`。
pub(crate) fn format_unix_date_utc(epoch_secs: i64) -> String {
    let days = epoch_secs.div_euclid(86_400);
    let z = days.saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096).div_euclid(365);
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2).div_euclid(153);
    let d = doy - (153 * mp + 2).div_euclid(5) + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!("{y:04}-{m:02}-{d:02}")
}

/// 将最后游玩时间戳（Unix 毫秒）格式化为本地化相对时间或 UTC 日期。
pub(crate) fn format_last_played_relative(
    last_played_ms: Option<i64>,
    now_ms: i64,
) -> Option<String> {
    let ts_ms = last_played_ms.filter(|v| *v > 0)?;
    let diff_secs = now_ms.saturating_sub(ts_ms) / 1_000;
    if diff_secs < 60 {
        return Some(t!("versions.world_played_just_now").to_string());
    }
    if diff_secs < 3_600 {
        let mins = diff_secs / 60;
        return Some(t!("versions.world_played_mins_ago", count = mins).to_string());
    }
    if diff_secs < 86_400 {
        let hours = diff_secs / 3_600;
        return Some(t!("versions.world_played_hours_ago", count = hours).to_string());
    }
    let days = diff_secs / 86_400;
    if days < 7 {
        return Some(t!("versions.world_played_days_ago", count = days).to_string());
    }
    let date = format_unix_date_utc(ts_ms.div_euclid(1_000));
    Some(t!("versions.world_played_on", date = date).to_string())
}

/// 返回当前系统时间对应的 Unix 毫秒时间戳。
pub(crate) fn current_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}
