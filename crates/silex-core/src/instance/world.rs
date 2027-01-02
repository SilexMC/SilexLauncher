//! 单人世界存档（`saves/<folder>/level.dat`）扫描与摘要读取。

mod cursor;
mod import;
pub mod model;
pub mod nbt;
mod parser;
mod utf8;

pub use import::{
    WorldImportFailure, WorldImportFailureKind, WorldImportReport, import_world_path,
    import_world_paths,
};
pub use model::{
    LEVEL_DAT_FILE_NAME, ScanWorldsReport, SkippedWorld, WORLD_ICON_FILE_NAME, WorldDifficulty,
    WorldGameMode, WorldSummary, WorldVersionInfo,
};
pub use nbt::{
    MAX_LEVEL_DAT_BYTES, MAX_NBT_DEPTH, MAX_NBT_NODES, NbtCompound, NbtTag, parse_nbt_bytes,
    parse_nbt_gzip_or_raw, read_nbt_file,
};
pub use parser::{load_world, scan_instance_worlds, scan_worlds};
