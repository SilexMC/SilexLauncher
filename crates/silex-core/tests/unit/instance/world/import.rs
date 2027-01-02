//! 单人世界存档导入（文件夹与 `.zip` 压缩包）白盒单元测试。

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::GzEncoder;
use uuid::Uuid;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::{
    WorldImportFailureKind, import_world_path, import_world_path_inner, import_world_paths,
    sanitize_world_dir_name,
};
use crate::instance::world::{LEVEL_DAT_FILE_NAME, WORLD_ICON_FILE_NAME, WorldGameMode};

/// 测试用临时目录守卫，离开作用域自动清理。
struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("silex-world-import-{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.path));
    }
}

/// 构造最小合法 GZip 压缩的 `level.dat` 字节流。
fn build_level_dat_bytes(level_name: &str, game_type: i32) -> Vec<u8> {
    let mut raw = Vec::new();
    // 根 TAG_Compound("")
    raw.push(10);
    raw.extend_from_slice(&0u16.to_be_bytes());
    // Data TAG_Compound("Data")
    raw.push(10);
    push_nbt_str(&mut raw, "Data");
    // LevelName TAG_String("LevelName")
    raw.push(8);
    push_nbt_str(&mut raw, "LevelName");
    push_nbt_str(&mut raw, level_name);
    // GameType TAG_Int("GameType")
    raw.push(3);
    push_nbt_str(&mut raw, "GameType");
    raw.extend_from_slice(&game_type.to_be_bytes());
    // 结束 Data 与根复合标签
    raw.push(0);
    raw.push(0);

    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw).unwrap();
    encoder.finish().unwrap()
}

fn push_nbt_str(buf: &mut Vec<u8>, text: &str) {
    let bytes = text.as_bytes();
    let len = u16::try_from(bytes.len()).unwrap();
    buf.extend_from_slice(&len.to_be_bytes());
    buf.extend_from_slice(bytes);
}

/// 在指定目录写入一个合法的测试世界。
fn create_world_dir(dir: &Path, level_name: &str, game_type: i32) {
    fs::create_dir_all(dir.join("region")).unwrap();
    fs::write(
        dir.join(LEVEL_DAT_FILE_NAME),
        build_level_dat_bytes(level_name, game_type),
    )
    .unwrap();
    fs::write(dir.join("region/r.0.0.mca"), b"dummy-region").unwrap();
    fs::write(dir.join(WORLD_ICON_FILE_NAME), b"png-bytes").unwrap();
}

/// 使用指定条目列表构造 `.zip` 压缩包（支持原样写入任意路径名用于测试 Zip Slip）。
fn create_zip_archive(path: &Path, entries: &[(&str, Option<&[u8]>)]) {
    let file = File::create(path).unwrap();
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default();

    for &(name, data) in entries {
        match data {
            Some(bytes) => {
                writer.start_file(name, options).unwrap();
                writer.write_all(bytes).unwrap();
            }
            None => {
                writer.add_directory(name, options).unwrap();
            }
        }
    }

    writer.finish().unwrap();
}

#[test]
fn import_direct_world_directory_succeeds() {
    let temp = TempDirGuard::new("direct-dir");
    let saves_dir = temp.path().join("saves");
    let src_world = temp.path().join("src/MySurvival");
    create_world_dir(&src_world, "My Survival World", 0);

    let summary = import_world_path(&saves_dir, &src_world).unwrap();
    assert_eq!(summary.folder_name, "MySurvival");
    assert_eq!(summary.level_name, "My Survival World");
    assert_eq!(summary.game_mode, WorldGameMode::Survival);
    assert_eq!(summary.world_dir, saves_dir.join("MySurvival"));
    assert!(summary.icon_path.is_some());
    assert_eq!(
        fs::read(summary.world_dir.join("region/r.0.0.mca")).unwrap(),
        b"dummy-region"
    );
}

#[test]
fn import_wrapped_single_subdir_unwraps_automatically() {
    let temp = TempDirGuard::new("wrapped-dir");
    let saves_dir = temp.path().join("saves");
    let outer_dir = temp.path().join("download_wrapper");
    let inner_world = outer_dir.join("SkyBlock");
    create_world_dir(&inner_world, "SkyBlock Map", 1);

    let summary = import_world_path(&saves_dir, &outer_dir).unwrap();
    assert_eq!(summary.folder_name, "SkyBlock");
    assert_eq!(summary.level_name, "SkyBlock Map");
    assert_eq!(summary.game_mode, WorldGameMode::Creative);
    assert!(
        saves_dir
            .join("SkyBlock")
            .join(LEVEL_DAT_FILE_NAME)
            .is_file()
    );
}

#[test]
fn import_zip_with_root_level_dat_uses_zip_stem() {
    let temp = TempDirGuard::new("zip-root");
    let saves_dir = temp.path().join("saves");
    let zip_path = temp.path().join("FlatWorld.ZIP");
    let level_dat = build_level_dat_bytes("Flat World", 1);

    create_zip_archive(
        &zip_path,
        &[
            ("level.dat", Some(&level_dat)),
            ("region/", None),
            ("region/r.0.0.mca", Some(b"chunk-data")),
        ],
    );

    let summary = import_world_path(&saves_dir, &zip_path).unwrap();
    assert_eq!(summary.folder_name, "FlatWorld");
    assert_eq!(summary.level_name, "Flat World");
    assert_eq!(summary.game_mode, WorldGameMode::Creative);
    assert_eq!(
        fs::read(summary.world_dir.join("region/r.0.0.mca")).unwrap(),
        b"chunk-data"
    );
}

#[test]
fn import_zip_with_wrapped_subdir_strips_prefix() {
    let temp = TempDirGuard::new("zip-wrapped");
    let saves_dir = temp.path().join("saves");
    let zip_path = temp.path().join("bundle.zip");
    let level_dat = build_level_dat_bytes("Adventure Realm", 2);

    create_zip_archive(
        &zip_path,
        &[
            ("outer/AdventureMap/", None),
            ("outer/AdventureMap/level.dat", Some(&level_dat)),
            ("outer/AdventureMap/data/idcounts.dat", Some(b"ids")),
        ],
    );

    let summary = import_world_path(&saves_dir, &zip_path).unwrap();
    assert_eq!(summary.folder_name, "AdventureMap");
    assert_eq!(summary.level_name, "Adventure Realm");
    assert_eq!(summary.game_mode, WorldGameMode::Adventure);
    assert!(saves_dir.join("AdventureMap/data/idcounts.dat").is_file());
    assert!(!saves_dir.join("AdventureMap/outer").exists());
}

#[test]
fn import_duplicate_name_allocates_numbered_suffix() {
    let temp = TempDirGuard::new("dup-name");
    let saves_dir = temp.path().join("saves");
    let src_world = temp.path().join("src/Alpha");
    create_world_dir(&src_world, "Alpha", 0);

    let first = import_world_path(&saves_dir, &src_world).unwrap();
    let second = import_world_path(&saves_dir, &src_world).unwrap();
    let third = import_world_path(&saves_dir, &src_world).unwrap();

    assert_eq!(first.folder_name, "Alpha");
    assert_eq!(second.folder_name, "Alpha (2)");
    assert_eq!(third.folder_name, "Alpha (3)");
}

#[test]
fn import_missing_level_dat_fails_without_leaving_residue() {
    let temp = TempDirGuard::new("missing-level-dat");
    let saves_dir = temp.path().join("saves");
    let empty_dir = temp.path().join("empty_world");
    fs::create_dir_all(&empty_dir).unwrap();

    let err = import_world_path_inner(&saves_dir, &empty_dir)
        .err()
        .unwrap();
    assert_eq!(err.kind, WorldImportFailureKind::MissingLevelDat);

    let zip_path = temp.path().join("no_level.zip");
    create_zip_archive(&zip_path, &[("readme.txt", Some(b"hello"))]);
    let zip_err = import_world_path_inner(&saves_dir, &zip_path)
        .err()
        .unwrap();
    assert_eq!(zip_err.kind, WorldImportFailureKind::MissingLevelDat);

    let remaining: Vec<_> = fs::read_dir(&saves_dir).unwrap().collect();
    assert!(remaining.is_empty());
}

#[test]
fn import_zip_rejects_zip_slip_paths() {
    let temp = TempDirGuard::new("zip-slip");
    let saves_dir = temp.path().join("saves");
    let level_dat = build_level_dat_bytes("Malicious", 0);

    let slip_zip = temp.path().join("slip.zip");
    create_zip_archive(
        &slip_zip,
        &[
            ("level.dat", Some(&level_dat)),
            ("../evil.txt", Some(b"pwned")),
        ],
    );
    let err = import_world_path_inner(&saves_dir, &slip_zip)
        .err()
        .unwrap();
    assert_eq!(err.kind, WorldImportFailureKind::UnsafeArchivePath);
    assert!(!temp.path().join("evil.txt").exists());

    let abs_zip = temp.path().join("abs.zip");
    create_zip_archive(
        &abs_zip,
        &[
            ("level.dat", Some(&level_dat)),
            ("/etc/passwd", Some(b"nope")),
        ],
    );
    let abs_err = import_world_path_inner(&saves_dir, &abs_zip).err().unwrap();
    assert_eq!(abs_err.kind, WorldImportFailureKind::UnsafeArchivePath);

    let drive_zip = temp.path().join("drive.zip");
    create_zip_archive(
        &drive_zip,
        &[
            ("level.dat", Some(&level_dat)),
            ("C:/evil.txt", Some(b"nope")),
        ],
    );
    let drive_err = import_world_path_inner(&saves_dir, &drive_zip)
        .err()
        .unwrap();
    assert_eq!(drive_err.kind, WorldImportFailureKind::UnsafeArchivePath);
}

#[test]
fn import_world_paths_aggregates_successes_and_failures() {
    let temp = TempDirGuard::new("batch-report");
    let saves_dir = temp.path().join("saves");

    let valid_dir = temp.path().join("src/ValidDir");
    create_world_dir(&valid_dir, "Valid Dir", 0);

    let valid_zip = temp.path().join("ValidZip.zip");
    let level_dat = build_level_dat_bytes("Valid Zip", 3);
    create_zip_archive(&valid_zip, &[("level.dat", Some(&level_dat))]);

    let missing_path = temp.path().join("does_not_exist");

    let unsupported_file = temp.path().join("notes.txt");
    fs::write(&unsupported_file, b"plain text").unwrap();

    let missing_level_dir = temp.path().join("no_level_dir");
    fs::create_dir_all(&missing_level_dir).unwrap();

    let bad_zip = temp.path().join("corrupted.zip");
    fs::write(&bad_zip, b"not-a-zip").unwrap();

    let slip_zip = temp.path().join("bad_slip.zip");
    create_zip_archive(
        &slip_zip,
        &[("level.dat", Some(&level_dat)), ("../escape", Some(b"x"))],
    );

    let report = import_world_paths(
        &saves_dir,
        &[
            valid_dir,
            missing_path.clone(),
            unsupported_file.clone(),
            valid_zip,
            missing_level_dir.clone(),
            bad_zip.clone(),
            slip_zip.clone(),
        ],
    );

    assert_eq!(report.imported.len(), 2);
    assert_eq!(report.imported[0].folder_name, "ValidDir");
    assert_eq!(report.imported[1].folder_name, "ValidZip");
    assert_eq!(report.imported[1].game_mode, WorldGameMode::Spectator);

    assert_eq!(report.failed.len(), 5);
    assert_eq!(report.failed[0].source, missing_path);
    assert_eq!(report.failed[0].kind, WorldImportFailureKind::NotFound);
    assert_eq!(report.failed[1].source, unsupported_file);
    assert_eq!(
        report.failed[1].kind,
        WorldImportFailureKind::UnsupportedFormat
    );
    assert_eq!(report.failed[2].source, missing_level_dir);
    assert_eq!(
        report.failed[2].kind,
        WorldImportFailureKind::MissingLevelDat
    );
    assert_eq!(report.failed[3].source, bad_zip);
    assert_eq!(
        report.failed[3].kind,
        WorldImportFailureKind::InvalidArchive
    );
    assert_eq!(report.failed[4].source, slip_zip);
    assert_eq!(
        report.failed[4].kind,
        WorldImportFailureKind::UnsafeArchivePath
    );
}

#[test]
fn import_rejects_recursive_saves_inside_source() {
    let temp = TempDirGuard::new("recursive-dest");
    let src_world = temp.path().join("MyWorld");
    create_world_dir(&src_world, "Recursive", 0);
    let saves_inside_src = src_world.join("saves");

    let err = import_world_path_inner(&saves_inside_src, &src_world)
        .err()
        .unwrap();
    assert_eq!(err.kind, WorldImportFailureKind::InvalidDestination);
}

#[test]
fn sanitize_world_dir_name_handles_illegal_and_reserved_names() {
    assert_eq!(sanitize_world_dir_name("My:World*Name?"), "My_World_Name_");
    assert_eq!(sanitize_world_dir_name("CON"), "world");
    assert_eq!(sanitize_world_dir_name("nul.txt"), "world");
    assert_eq!(sanitize_world_dir_name("   ...   "), "world");
    assert_eq!(sanitize_world_dir_name("a..b"), "a_b");
    assert_eq!(sanitize_world_dir_name("Normal World."), "Normal World");
}
