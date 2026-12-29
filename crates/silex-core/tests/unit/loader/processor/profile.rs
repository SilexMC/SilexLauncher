//! `install_profile.json` 数据变量替换与累计解压预算单元测试。

use super::*;
use std::fs;
use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

#[test]
fn replace_braces_handles_nested_unclosed_and_single_pass() {
    let vars = BTreeMap::from([
        ("KEY".to_owned(), "val".to_owned()),
        ("TRICK".to_owned(), "{OTHER}".to_owned()),
        ("OTHER".to_owned(), "BAD".to_owned()),
    ]);
    assert_eq!(replace_braces_single_pass("{a {KEY}", &vars), "{a val");
    assert_eq!(
        replace_braces_single_pass("{a {b {KEY}", &vars),
        "{a {b val"
    );
    assert_eq!(replace_braces_single_pass("{{KEY}}", &vars), "{val}");
    assert_eq!(replace_braces_single_pass("{unclosed", &vars), "{unclosed");
    assert_eq!(replace_braces_single_pass("{TRICK}", &vars), "{OTHER}");
}

#[test]
fn resolve_data_map_enforces_cumulative_budget_and_cleans_up() -> Result<()> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("silex-data-budget-{nanos}"));
    fs::create_dir_all(&dir).map_err(|source| CoreError::io(&dir, source))?;
    let zip_path = dir.join("installer.jar");
    let work_dir = dir.join("work");
    let res = (|| -> Result<()> {
        let file = File::create(&zip_path).map_err(|source| CoreError::io(&zip_path, source))?;
        let mut writer = ZipWriter::new(file);
        for name in ["data/a.bin", "data/b.bin", "data/c.bin"] {
            writer
                .start_file(name, SimpleFileOptions::default())
                .map_err(|e| CoreError::InvalidMetadata {
                    detail: e.to_string(),
                })?;
            writer
                .write_all(b"12345678")
                .map_err(|source| CoreError::io(&zip_path, source))?;
        }
        writer.finish().map_err(|e| CoreError::InvalidMetadata {
            detail: e.to_string(),
        })?;
        let profile = InstallProfile::from_json_str(
            r#"{"data":{"A":{"client":"/data/a.bin"},"B":{"client":"/data/b.bin"},"C":{"client":"/data/c.bin"}}}"#,
        )?;
        let mut archive =
            ZipArchive::new(File::open(&zip_path).map_err(|s| CoreError::io(&zip_path, s))?)
                .map_err(|e| CoreError::InvalidMetadata {
                    detail: e.to_string(),
                })?;
        let builtins = BuiltinDataVars {
            minecraft_jar: &dir,
            minecraft_version: "1.21.1",
            shared_dir: &dir,
            installer_jar: &zip_path,
            libraries_dir: &dir,
        };
        assert!(matches!(
            resolve_data_map_with_limit(&profile, &mut archive, &work_dir, &builtins, 16),
            Err(CoreError::InvalidMetadata { .. })
        ));
        assert!(!work_dir.join("data/c.bin").exists());
        Ok(())
    })();
    let _ = fs::remove_dir_all(&dir);
    res
}
