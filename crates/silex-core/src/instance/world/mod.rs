//! 单人世界存档（`saves/<folder>/level.dat`）扫描与摘要读取。

mod cursor;
pub mod model;
pub mod nbt;
mod utf8;

use std::cmp::Ordering;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use crate::error::{CoreError, Result};
use crate::instance::manifest::InstanceRecord;
use crate::platform::config::validate_safe_id;

pub use model::{
    LEVEL_DAT_FILE_NAME, ScanWorldsReport, SkippedWorld, WORLD_ICON_FILE_NAME, WorldDifficulty,
    WorldGameMode, WorldSummary,
};
pub use nbt::{
    MAX_LEVEL_DAT_BYTES, MAX_NBT_DEPTH, MAX_NBT_NODES, NbtCompound, NbtTag, parse_nbt_bytes,
    parse_nbt_gzip_or_raw, read_nbt_file,
};

/// 读取并解析单个世界存档目录（要求包含合法 `level.dat` 与 `Data` 复合节点）。
pub fn load_world(world_dir: &Path) -> Result<WorldSummary> {
    let folder_name = world_dir
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| CoreError::InvalidMetadata {
            detail: format!("invalid world directory name: {}", world_dir.display()),
        })?
        .to_owned();
    validate_safe_id("world_folder", &folder_name)?;

    let level_dat_path = world_dir.join(LEVEL_DAT_FILE_NAME);
    let root = read_nbt_file(&level_dat_path)?;
    let data = root
        .get("Data")
        .and_then(NbtTag::as_compound)
        .ok_or_else(|| CoreError::InvalidMetadata {
            detail: format!("missing Data compound in {}", level_dat_path.display()),
        })?;

    let level_name = data
        .get("LevelName")
        .and_then(NbtTag::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| folder_name.clone());

    let game_mode = data
        .get("GameType")
        .and_then(NbtTag::as_i32)
        .map(WorldGameMode::from_nbt_id)
        .unwrap_or(WorldGameMode::Survival);

    let hardcore = data
        .get("hardcore")
        .and_then(NbtTag::as_bool)
        .unwrap_or(false);
    let allow_commands = data
        .get("allowCommands")
        .and_then(NbtTag::as_bool)
        .unwrap_or(false);
    let difficulty = data
        .get("Difficulty")
        .and_then(NbtTag::as_i8)
        .map(WorldDifficulty::from_nbt_id);
    let difficulty_locked = data
        .get("DifficultyLocked")
        .and_then(NbtTag::as_bool)
        .unwrap_or(false);

    let version_compound = data.get("Version").and_then(NbtTag::as_compound);
    let version_name = version_compound
        .and_then(|v| v.get("Name"))
        .and_then(NbtTag::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let data_version = version_compound
        .and_then(|v| v.get("Id"))
        .and_then(NbtTag::as_i32)
        .or_else(|| data.get("DataVersion").and_then(NbtTag::as_i32));
    let is_snapshot = version_compound
        .and_then(|v| v.get("Snapshot"))
        .and_then(NbtTag::as_bool)
        .unwrap_or(false);

    let last_played_ms = data
        .get("LastPlayed")
        .and_then(NbtTag::as_i64)
        .filter(|ts| *ts > 0);

    let candidate_icon = world_dir.join(WORLD_ICON_FILE_NAME);
    let icon_path = candidate_icon.is_file().then_some(candidate_icon);

    Ok(WorldSummary {
        folder_name,
        world_dir: world_dir.to_path_buf(),
        level_name,
        game_mode,
        hardcore,
        allow_commands,
        difficulty,
        difficulty_locked,
        version_name,
        data_version,
        is_snapshot,
        last_played_ms,
        icon_path,
    })
}

/// 扫描指定 `saves/` 目录下的全部单人世界存档；缺失或损坏的目录容错记入 `skipped`。
pub fn scan_worlds(saves_dir: &Path) -> Result<ScanWorldsReport> {
    let entries = match fs::read_dir(saves_dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(ScanWorldsReport::default()),
        Err(source) => {
            return Err(CoreError::Io {
                path: saves_dir.to_path_buf(),
                source,
            });
        }
    };

    let mut report = ScanWorldsReport::default();
    for entry in entries {
        let entry = entry.map_err(|source| CoreError::Io {
            path: saves_dir.to_path_buf(),
            source,
        })?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let folder_name = entry.file_name().to_string_lossy().into_owned();
        let level_dat = path.join(LEVEL_DAT_FILE_NAME);
        if !level_dat.is_file() {
            report.skipped.push(SkippedWorld {
                folder_name,
                path,
                reason: format!("missing {LEVEL_DAT_FILE_NAME}"),
            });
            continue;
        }
        match load_world(&path) {
            Ok(summary) => report.worlds.push(summary),
            Err(err) => report.skipped.push(SkippedWorld {
                folder_name,
                path,
                reason: err.to_string(),
            }),
        }
    }

    report.worlds.sort_by(|a, b| {
        match (a.last_played_ms, b.last_played_ms) {
            (Some(ta), Some(tb)) => tb.cmp(&ta),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
        .then_with(|| a.level_name.cmp(&b.level_name))
        .then_with(|| a.folder_name.cmp(&b.folder_name))
    });
    report
        .skipped
        .sort_by(|a, b| a.folder_name.cmp(&b.folder_name));

    Ok(report)
}

/// 扫描指定方案 A 独立实例的 `saves/` 目录。
pub fn scan_instance_worlds(record: &InstanceRecord) -> Result<ScanWorldsReport> {
    scan_worlds(&record.saves_dir())
}
