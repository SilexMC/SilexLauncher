//! 单人世界存档 NBT（GZip / 未压缩）解析、扫描排序与安全防炸弹单元测试。

use std::fs;
use std::io::Write;
use std::path::Path;

use flate2::Compression;
use flate2::write::GzEncoder;
use silex_core::error::{CoreError, Result};
use silex_core::instance::world::{MAX_NBT_DEPTH, NbtTag, parse_nbt_bytes, parse_nbt_gzip_or_raw};
use silex_core::instance::{
    CreateInstanceRequest, InstanceManager, LEVEL_DAT_FILE_NAME, WORLD_ICON_FILE_NAME,
    WorldDifficulty, WorldGameMode, load_world, scan_instance_worlds, scan_worlds,
};

use super::TempDirGuard;

/// 极简大端 NBT 测试编码器（仅用于构造测试夹具）。
struct NbtWriter {
    buf: Vec<u8>,
}

impl NbtWriter {
    fn new() -> Self {
        Self { buf: Vec::new() }
    }

    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    fn i8(&mut self, v: i8) {
        self.buf.push(v as u8);
    }

    fn i16(&mut self, v: i16) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    fn i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    fn i64(&mut self, v: i64) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    fn f32(&mut self, v: f32) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    fn f64(&mut self, v: f64) {
        self.buf.extend_from_slice(&v.to_be_bytes());
    }

    fn nbt_str(&mut self, s: &str) {
        let bytes = s.as_bytes();
        let len = u16::try_from(bytes.len()).unwrap_or(u16::MAX);
        self.buf.extend_from_slice(&len.to_be_bytes());
        self.buf.extend_from_slice(&bytes[..usize::from(len)]);
    }

    fn tag_header(&mut self, tag_id: u8, name: &str) {
        self.u8(tag_id);
        self.nbt_str(name);
    }

    fn finish(self) -> Vec<u8> {
        self.buf
    }
}

fn gzip_compress(raw: &[u8]) -> Result<Vec<u8>> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(raw).map_err(|source| CoreError::Io {
        path: Path::new("memory.gz").to_path_buf(),
        source,
    })?;
    encoder.finish().map_err(|source| CoreError::Io {
        path: Path::new("memory.gz").to_path_buf(),
        source,
    })
}

fn write_bytes(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| CoreError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    fs::write(path, data).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })
}

struct LevelDatFixture<'a> {
    level_name: Option<&'a str>,
    game_type: i32,
    hardcore: bool,
    allow_commands: bool,
    difficulty: i8,
    difficulty_locked: bool,
    last_played: i64,
    version: Option<(&'a str, i32, bool)>,
}

fn build_level_dat(f: &LevelDatFixture<'_>) -> Vec<u8> {
    let mut w = NbtWriter::new();
    w.tag_header(10, "");
    w.tag_header(10, "Data");

    if let Some(name) = f.level_name {
        w.tag_header(8, "LevelName");
        w.nbt_str(name);
    }
    w.tag_header(3, "GameType");
    w.i32(f.game_type);
    w.tag_header(1, "hardcore");
    w.i8(i8::from(f.hardcore));
    w.tag_header(1, "allowCommands");
    w.i8(i8::from(f.allow_commands));
    w.tag_header(1, "Difficulty");
    w.i8(f.difficulty);
    w.tag_header(1, "DifficultyLocked");
    w.i8(i8::from(f.difficulty_locked));
    w.tag_header(4, "LastPlayed");
    w.i64(f.last_played);

    if let Some((ver_name, data_ver, is_snapshot)) = f.version {
        w.tag_header(10, "Version");
        w.tag_header(8, "Name");
        w.nbt_str(ver_name);
        w.tag_header(3, "Id");
        w.i32(data_ver);
        w.tag_header(1, "Snapshot");
        w.i8(i8::from(is_snapshot));
        w.u8(0);
    }

    // 附带一个多类型字段覆盖其他 Tag 分支
    w.tag_header(2, "SpawnAngle");
    w.i16(90);
    w.tag_header(5, "BorderCenterX");
    w.f32(1.5);
    w.tag_header(6, "BorderSize");
    w.f64(59_999_968.0);
    w.tag_header(11, "UUID");
    w.i32(4);
    for v in [1, 2, 3, 4] {
        w.i32(v);
    }
    w.tag_header(12, "LongSample");
    w.i32(2);
    w.i64(100);
    w.i64(-200);
    w.tag_header(7, "ByteSample");
    w.i32(2);
    w.i8(7);
    w.i8(-8);

    w.u8(0); // end Data
    w.u8(0); // end root
    w.finish()
}

#[test]
fn parses_modern_gzip_level_dat_with_unicode_and_icon() -> Result<()> {
    let guard = TempDirGuard::new("world-modern")?;
    let world_dir = guard.path().join("my-survival");
    let raw = build_level_dat(&LevelDatFixture {
        level_name: Some("燧石生存世界"),
        game_type: 0,
        hardcore: true,
        allow_commands: false,
        difficulty: 3,
        difficulty_locked: true,
        last_played: 1_735_000_000_123,
        version: Some(("1.21.4", 4189, false)),
    });
    let gz = gzip_compress(&raw)?;
    write_bytes(&world_dir.join(LEVEL_DAT_FILE_NAME), &gz)?;
    write_bytes(&world_dir.join(WORLD_ICON_FILE_NAME), b"\x89PNGfake")?;

    let summary = load_world(&world_dir)?;
    assert_eq!(summary.folder_name, "my-survival");
    assert_eq!(summary.level_name, "燧石生存世界");
    assert_eq!(summary.game_mode, WorldGameMode::Survival);
    assert!(summary.hardcore);
    assert!(!summary.allow_commands);
    assert_eq!(summary.difficulty, Some(WorldDifficulty::Hard));
    assert!(summary.difficulty_locked);
    assert_eq!(summary.version.name.as_deref(), Some("1.21.4"));
    assert_eq!(summary.version.data_version, Some(4189));
    assert!(!summary.version.is_snapshot);
    assert_eq!(summary.last_played_ms, Some(1_735_000_000_123));
    assert_eq!(
        summary.icon_path,
        Some(world_dir.join(WORLD_ICON_FILE_NAME))
    );
    Ok(())
}

#[test]
fn parses_legacy_uncompressed_nbt_and_falls_back_level_name() -> Result<()> {
    let guard = TempDirGuard::new("world-legacy")?;
    let world_dir = guard.path().join("OldWorld");
    let raw = build_level_dat(&LevelDatFixture {
        level_name: None,
        game_type: 1,
        hardcore: false,
        allow_commands: true,
        difficulty: 1,
        difficulty_locked: false,
        last_played: 0,
        version: None,
    });
    write_bytes(&world_dir.join(LEVEL_DAT_FILE_NAME), &raw)?;

    let summary = load_world(&world_dir)?;
    assert_eq!(summary.folder_name, "OldWorld");
    assert_eq!(summary.level_name, "OldWorld");
    assert_eq!(summary.game_mode, WorldGameMode::Creative);
    assert!(!summary.hardcore);
    assert!(summary.allow_commands);
    assert_eq!(summary.difficulty, Some(WorldDifficulty::Easy));
    assert!(summary.version.name.is_none());
    assert!(summary.version.data_version.is_none());
    assert!(summary.last_played_ms.is_none());
    assert!(summary.icon_path.is_none());
    Ok(())
}

#[test]
fn scans_sorts_and_skips_corrupted_worlds_without_failing() -> Result<()> {
    let guard = TempDirGuard::new("world-scan")?;
    let manager = InstanceManager::from_root(guard.path());
    let record = manager.create(CreateInstanceRequest::new("Test", "1.21.4"))?;

    // 缺失 saves 目录时应返回空报告
    let missing_report = scan_worlds(&guard.path().join("no-such-saves"))?;
    assert!(missing_report.worlds.is_empty());
    assert!(missing_report.skipped.is_empty());

    let saves = record.saves_dir();
    let older = build_level_dat(&LevelDatFixture {
        level_name: Some("Older"),
        game_type: 2,
        hardcore: false,
        allow_commands: false,
        difficulty: 2,
        difficulty_locked: false,
        last_played: 1_000,
        version: Some(("1.20.4", 3700, false)),
    });
    let newer = build_level_dat(&LevelDatFixture {
        level_name: Some("Newer"),
        game_type: 3,
        hardcore: false,
        allow_commands: true,
        difficulty: 0,
        difficulty_locked: false,
        last_played: 9_000,
        version: Some(("24w14a", 3800, true)),
    });
    let unplayed = build_level_dat(&LevelDatFixture {
        level_name: Some("Unplayed"),
        game_type: 0,
        hardcore: false,
        allow_commands: false,
        difficulty: 2,
        difficulty_locked: false,
        last_played: 0,
        version: None,
    });

    write_bytes(
        &saves.join("w-older").join(LEVEL_DAT_FILE_NAME),
        &gzip_compress(&older)?,
    )?;
    write_bytes(
        &saves.join("w-newer").join(LEVEL_DAT_FILE_NAME),
        &gzip_compress(&newer)?,
    )?;
    write_bytes(
        &saves.join("w-unplayed").join(LEVEL_DAT_FILE_NAME),
        &unplayed,
    )?;

    // 普通文件应被忽略
    write_bytes(&saves.join("README.txt"), b"ignore")?;
    // 缺失 level.dat
    fs::create_dir_all(saves.join("bad-missing")).map_err(|source| CoreError::Io {
        path: saves.join("bad-missing"),
        source,
    })?;
    // 损坏 gzip
    write_bytes(
        &saves.join("bad-gzip").join(LEVEL_DAT_FILE_NAME),
        b"\x1f\x8b\x08not-valid-gzip",
    )?;
    // 截断 NBT
    write_bytes(
        &saves.join("bad-truncated").join(LEVEL_DAT_FILE_NAME),
        &[10, 0, 0, 10, 0, 4, b'D'],
    )?;
    // 缺少 Data compound
    let mut no_data = NbtWriter::new();
    no_data.tag_header(10, "");
    no_data.tag_header(8, "Other");
    no_data.nbt_str("hello");
    no_data.u8(0);
    write_bytes(
        &saves.join("bad-no-data").join(LEVEL_DAT_FILE_NAME),
        &no_data.finish(),
    )?;

    let report = scan_instance_worlds(&record)?;
    let folders: Vec<&str> = report
        .worlds
        .iter()
        .map(|w| w.folder_name.as_str())
        .collect();
    assert_eq!(folders, vec!["w-newer", "w-older", "w-unplayed"]);
    assert!(report.worlds[0].version.is_snapshot);

    let skipped: Vec<&str> = report
        .skipped
        .iter()
        .map(|s| s.folder_name.as_str())
        .collect();
    assert_eq!(
        skipped,
        vec!["bad-gzip", "bad-missing", "bad-no-data", "bad-truncated"]
    );
    Ok(())
}

#[test]
fn rejects_tag_end_list_bomb_oversized_arrays_and_excessive_depth() {
    // 1. TAG_List(TAG_End, len = 1_000_000) 炸弹
    let mut bomb = NbtWriter::new();
    bomb.tag_header(10, "");
    bomb.tag_header(9, "Bomb");
    bomb.u8(0); // TAG_End
    bomb.i32(1_000_000);
    bomb.u8(0);
    assert!(matches!(
        parse_nbt_bytes(&bomb.finish()),
        Err(CoreError::InvalidMetadata { .. })
    ));

    // 2. 越界 TAG_Int_Array 声明长度
    let mut huge_arr = NbtWriter::new();
    huge_arr.tag_header(10, "");
    huge_arr.tag_header(11, "Huge");
    huge_arr.i32(100_000);
    huge_arr.i32(1);
    huge_arr.u8(0);
    assert!(matches!(
        parse_nbt_bytes(&huge_arr.finish()),
        Err(CoreError::InvalidMetadata { .. })
    ));

    // 3. 超深嵌套（> MAX_NBT_DEPTH）
    let mut deep = NbtWriter::new();
    deep.tag_header(10, "");
    for _ in 0..=MAX_NBT_DEPTH + 1 {
        deep.tag_header(10, "c");
    }
    for _ in 0..=MAX_NBT_DEPTH + 2 {
        deep.u8(0);
    }
    assert!(matches!(
        parse_nbt_gzip_or_raw(&deep.finish()),
        Err(CoreError::InvalidMetadata { .. })
    ));

    // 4. Modified UTF-8 空字符 0xC0 0x80 与 CESU-8 代理对（U+10400）安全解码
    let mut mutf8 = NbtWriter::new();
    mutf8.tag_header(10, "");
    mutf8.tag_header(8, "Name");
    let raw_bytes: &[u8] = &[b'A', 0xC0, 0x80, 0xED, 0xA0, 0x81, 0xED, 0xB0, 0x80];
    mutf8.i16(raw_bytes.len() as i16);
    mutf8.buf.extend_from_slice(raw_bytes);
    mutf8.u8(0);
    let parsed = parse_nbt_bytes(&mutf8.finish());
    assert!(parsed.is_ok());
    if let Ok(root) = parsed {
        assert_eq!(
            root.get("Name").and_then(NbtTag::as_str),
            Some("A\0\u{10400}")
        );
    }
}
