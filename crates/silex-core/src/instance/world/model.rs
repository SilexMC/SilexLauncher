//! 单人世界存档摘要模型与扫描报告定义。

use std::path::PathBuf;

/// 世界主元数据文件名（位于 `saves/<folder>/level.dat`）。
pub const LEVEL_DAT_FILE_NAME: &str = "level.dat";

/// 世界缩略图文件名（位于 `saves/<folder>/icon.png`）。
pub const WORLD_ICON_FILE_NAME: &str = "icon.png";

/// 世界默认游戏模式（对应 `level.dat` 中 `Data.GameType`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorldGameMode {
    /// 生存模式（`0`）。
    Survival,
    /// 创造模式（`1`）。
    Creative,
    /// 冒险模式（`2`）。
    Adventure,
    /// 旁观模式（`3`）。
    Spectator,
    /// 未知或扩展游戏模式 ID。
    Unknown(i32),
}

impl WorldGameMode {
    /// 从 `level.dat` 的 `GameType` 整型值映射游戏模式。
    pub fn from_nbt_id(id: i32) -> Self {
        match id {
            0 => Self::Survival,
            1 => Self::Creative,
            2 => Self::Adventure,
            3 => Self::Spectator,
            other => Self::Unknown(other),
        }
    }
}

/// 世界难度等级（对应 `level.dat` 中 `Data.Difficulty`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorldDifficulty {
    /// 和平（`0`）。
    Peaceful,
    /// 简单（`1`）。
    Easy,
    /// 普通（`2`）。
    Normal,
    /// 困难（`3`）。
    Hard,
    /// 未知或扩展难度值。
    Unknown(i8),
}

impl WorldDifficulty {
    /// 从 `level.dat` 的 `Difficulty` 字节值映射难度等级。
    pub fn from_nbt_id(id: i8) -> Self {
        match id {
            0 => Self::Peaceful,
            1 => Self::Easy,
            2 => Self::Normal,
            3 => Self::Hard,
            other => Self::Unknown(other),
        }
    }
}

/// 单人世界存档的版本元数据（对应 `Data.Version` 复合标签与 `Data.DataVersion`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorldVersionInfo {
    /// 存档最后保存时的 Minecraft 版本名称（`Data.Version.Name`）。
    pub name: Option<String>,
    /// 存档数据版本号（优先 `Data.Version.Id`，缺失时回退 `Data.DataVersion`）。
    pub data_version: Option<i32>,
    /// 是否为快照版本存档（`Data.Version.Snapshot`）。
    pub is_snapshot: bool,
}

/// 单个单人世界存档的解析摘要。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldSummary {
    /// 存档文件夹名（作为 QuickPlay 与路径定位的稳定标识）。
    pub folder_name: String,
    /// 存档目录完整路径（`saves/<folder_name>`）。
    pub world_dir: PathBuf,
    /// 游戏内展示的世界名称（`Data.LevelName`，缺失或空白时回退 `folder_name`）。
    pub level_name: String,
    /// 默认游戏模式（`Data.GameType`）。
    pub game_mode: WorldGameMode,
    /// 是否为极限模式（`Data.hardcore`）。
    pub hardcore: bool,
    /// 是否允许作弊命令（`Data.allowCommands`）。
    pub allow_commands: bool,
    /// 可选难度等级（`Data.Difficulty`）。
    pub difficulty: Option<WorldDifficulty>,
    /// 是否锁定难度（`Data.DifficultyLocked`）。
    pub difficulty_locked: bool,
    /// 存档版本信息。
    pub version: WorldVersionInfo,
    /// 最后游玩时间戳（Unix Epoch 毫秒，对应 `Data.LastPlayed`；非正值视为 `None`）。
    pub last_played_ms: Option<i64>,
    /// 可选世界缩略图路径（存在 `icon.png` 文件时为 `Some`）。
    pub icon_path: Option<PathBuf>,
}

/// 扫描 `saves/` 目录时被容错跳过的条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedWorld {
    /// 被跳过的子目录名。
    pub folder_name: String,
    /// 子目录完整路径。
    pub path: PathBuf,
    /// 跳过原因摘要。
    pub reason: String,
}

/// `saves/` 目录扫描结果报告。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScanWorldsReport {
    /// 成功解析的世界存档列表（按 `last_played_ms` 降序、`level_name` 升序、`folder_name` 升序排列）。
    pub worlds: Vec<WorldSummary>,
    /// 缺失或损坏 `level.dat` 而被跳过的目录列表（按 `folder_name` 升序排列）。
    pub skipped: Vec<SkippedWorld>,
}
