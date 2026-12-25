//! `install_profile.json` 模型、变量展开与 JAR `Main-Class` 安全解析。

use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::game::loader::io_err;
use crate::game::loader::processor::archive::{
    MAX_ARCHIVE_ENTRY_BYTES, MAX_ARCHIVE_TOTAL_BYTES, copy_zip_entry_to_file_bounded,
    join_safe_relative_path, read_zip_entry_string,
};
use crate::game::minecraft::Library;
use crate::game::minecraft::maven::MavenCoordinate;

/// 现代 Forge / NeoForge 安装器内的 `install_profile.json` 核心模型。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InstallProfile {
    /// 规范版本（通常为 `1`）。
    #[serde(default)]
    pub spec: Option<u32>,
    /// 安装器目标 profile 名称（如 `forge` / `neoforge`）。
    #[serde(default)]
    pub profile: Option<String>,
    /// 安装器生成的目标版本 ID。
    #[serde(default)]
    pub version: Option<String>,
    /// 继承的 Minecraft 原版版本号。
    #[serde(default)]
    pub minecraft: Option<String>,
    /// 归档内 `version.json` 的相对路径（默认 `/version.json`）。
    #[serde(default)]
    pub json: Option<String>,
    /// 处理器变量字典。
    #[serde(default)]
    pub data: BTreeMap<String, ProfileDataValue>,
    /// 需要下载或预置的依赖库列表。
    #[serde(default)]
    pub libraries: Vec<Library>,
    /// 按序执行的 Java 后处理器列表。
    #[serde(default)]
    pub processors: Vec<ProcessorSpec>,
}

impl InstallProfile {
    /// 从 JSON 字符串解析 `install_profile.json`。
    pub fn from_json_str(raw: &str) -> Result<Self> {
        serde_json::from_str(raw).map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to parse install_profile.json: {err}"),
        })
    }
}

/// `install_profile.json` 中 `data` 字典的单条客户端/服务端取值。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileDataValue {
    /// 客户端使用的取值模板。
    pub client: String,
    /// 服务端使用的取值模板（可选）。
    #[serde(default)]
    pub server: Option<String>,
}

/// 单条 Java 后处理器定义。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessorSpec {
    /// 适用端列表（为空或包含 `"client"` 时在客户端安装中执行）。
    #[serde(default)]
    pub sides: Vec<String>,
    /// 处理器主 JAR 的 Maven 坐标。
    pub jar: String,
    /// 处理器运行时追加的 Classpath Maven 坐标列表。
    #[serde(default)]
    pub classpath: Vec<String>,
    /// 处理器命令行参数模板列表。
    #[serde(default)]
    pub args: Vec<String>,
    /// 预期输出文件路径模板 -> 预期 SHA-1 摘要（或变量引用）。
    #[serde(default)]
    pub outputs: BTreeMap<String, String>,
}

impl ProcessorSpec {
    /// 判断该处理器是否需要在客户端安装流程中执行。
    pub fn applies_to_client(&self) -> bool {
        self.sides.is_empty() || self.sides.iter().any(|side| side == "client")
    }
}

/// 构造 `data` 变量映射所需的内置路径与版本信息。
pub(crate) struct BuiltinDataVars<'a> {
    pub minecraft_jar: &'a Path,
    pub minecraft_version: &'a str,
    pub shared_dir: &'a Path,
    pub installer_jar: &'a Path,
    pub libraries_dir: &'a Path,
}

/// 构建处理器变量替换映射，并按需将 `/data/...` 归档资源安全解压至 `work_dir`。
pub(crate) fn resolve_data_map(
    profile: &InstallProfile,
    archive: &mut ZipArchive<File>,
    work_dir: &Path,
    builtins: &BuiltinDataVars<'_>,
) -> Result<BTreeMap<String, String>> {
    resolve_data_map_with_limit(
        profile,
        archive,
        work_dir,
        builtins,
        MAX_ARCHIVE_TOTAL_BYTES,
    )
}

/// 在指定累计解压预算内构建处理器变量替换映射并安全解压 `/data/...` 资源。
pub(crate) fn resolve_data_map_with_limit(
    profile: &InstallProfile,
    archive: &mut ZipArchive<File>,
    work_dir: &Path,
    builtins: &BuiltinDataVars<'_>,
    max_total_bytes: u64,
) -> Result<BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    map.insert("SIDE".to_owned(), "client".to_owned());
    map.insert(
        "MINECRAFT_JAR".to_owned(),
        builtins.minecraft_jar.to_string_lossy().into_owned(),
    );
    map.insert(
        "MINECRAFT_VERSION".to_owned(),
        builtins.minecraft_version.to_owned(),
    );
    map.insert(
        "ROOT".to_owned(),
        builtins.shared_dir.to_string_lossy().into_owned(),
    );
    map.insert(
        "INSTALLER".to_owned(),
        builtins.installer_jar.to_string_lossy().into_owned(),
    );
    map.insert(
        "LIBRARY_DIR".to_owned(),
        builtins.libraries_dir.to_string_lossy().into_owned(),
    );

    let mut total_extracted_bytes = 0u64;
    for (key, value) in &profile.data {
        let raw = value.client.trim();
        let resolved = if let Some(inner) = strip_bracket_maven(raw) {
            resolve_maven_local_path(inner, builtins.libraries_dir)?
                .to_string_lossy()
                .into_owned()
        } else if let Some(literal) = strip_single_quotes(raw) {
            literal.to_owned()
        } else if raw.starts_with('/') {
            let rel = raw.trim_start_matches('/');
            let target = join_safe_relative_path(work_dir, rel)?;
            let mut entry = archive
                .by_name(rel)
                .map_err(|err| CoreError::InvalidMetadata {
                    detail: format!("installer data entry '{rel}' not found: {err}"),
                })?;
            let remaining = max_total_bytes.saturating_sub(total_extracted_bytes);
            let entry_limit = remaining.min(MAX_ARCHIVE_ENTRY_BYTES);
            let written = copy_zip_entry_to_file_bounded(&mut entry, &target, entry_limit)?;
            total_extracted_bytes = total_extracted_bytes.saturating_add(written);
            target.to_string_lossy().into_owned()
        } else {
            raw.to_owned()
        };
        map.insert(key.clone(), resolved);
    }

    Ok(map)
}

/// 展开单个处理器参数或输出模板（支持 `[maven:coord]`、`'literal'` 与单遍 `{KEY}` 替换）。
pub fn expand_processor_token(
    raw: &str,
    data_map: &BTreeMap<String, String>,
    libraries_dir: &Path,
) -> Result<String> {
    if let Some(coord) = strip_bracket_maven(raw) {
        return Ok(resolve_maven_local_path(coord, libraries_dir)?
            .to_string_lossy()
            .into_owned());
    }
    if let Some(literal) = strip_single_quotes(raw) {
        return Ok(literal.to_owned());
    }
    Ok(replace_braces_single_pass(raw, data_map))
}

/// 将 Maven 坐标解析为 `libraries_dir` 下的安全本地路径。
pub(crate) fn resolve_maven_local_path(coord_raw: &str, libraries_dir: &Path) -> Result<PathBuf> {
    let coord = MavenCoordinate::parse(coord_raw)?;
    join_safe_relative_path(libraries_dir, &coord.relative_path())
}

/// 读取 JAR 文件内 `META-INF/MANIFEST.MF` 的 `Main-Class`（遵循 Manifest 续行折叠规范）。
pub fn read_jar_main_class(jar_path: &Path) -> Result<String> {
    let file = File::open(jar_path).map_err(|source| io_err(jar_path, source))?;
    let mut archive = ZipArchive::new(file).map_err(|err| CoreError::InvalidMetadata {
        detail: format!(
            "failed to open processor jar '{}': {err}",
            jar_path.display()
        ),
    })?;
    let manifest = read_zip_entry_string(&mut archive, "META-INF/MANIFEST.MF")?;
    parse_manifest_main_class(&manifest).ok_or_else(|| CoreError::InvalidMetadata {
        detail: format!(
            "processor jar '{}' is missing valid Main-Class in MANIFEST.MF",
            jar_path.display()
        ),
    })
}

/// 按 JAR Manifest 规范折叠续行并提取经安全校验的 `Main-Class` 字段。
pub fn parse_manifest_main_class(manifest_text: &str) -> Option<String> {
    let mut unfolded: Vec<String> = Vec::new();
    for line in manifest_text.split('\n').map(|l| l.trim_end_matches('\r')) {
        if let Some(cont) = line.strip_prefix(' ') {
            if let Some(last) = unfolded.last_mut() {
                last.push_str(cont);
            }
        } else {
            unfolded.push(line.to_owned());
        }
    }

    for line in unfolded {
        if let Some((key, val)) = line.split_once(':')
            && key.trim().eq_ignore_ascii_case("Main-Class")
        {
            let trimmed = val.trim();
            return is_valid_java_main_class(trimmed).then(|| trimmed.to_owned());
        }
    }
    None
}

/// 校验 JAR `Main-Class` 是否为合法 Java 全限定类名，阻断 JVM 参数与 `@argfile` 注入。
fn is_valid_java_main_class(name: &str) -> bool {
    if name.is_empty()
        || name.starts_with('-')
        || name.starts_with('@')
        || name.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    let mut count = 0usize;
    for seg in name.split('.') {
        count += 1;
        let mut chars = seg.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        if !(first.is_ascii_alphabetic() || first == '_' || first == '$')
            || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        {
            return false;
        }
    }
    count > 0
}

fn strip_bracket_maven(s: &str) -> Option<&str> {
    s.strip_prefix('[').and_then(|rest| rest.strip_suffix(']'))
}

fn strip_single_quotes(s: &str) -> Option<&str> {
    if s.len() >= 2 {
        s.strip_prefix('\'')
            .and_then(|rest| rest.strip_suffix('\''))
    } else {
        None
    }
}

/// 单遍替换 `{KEY}` 模板变量，避免替换值自身触发二次展开并正确处理未闭合 `{`。
fn replace_braces_single_pass(template: &str, vars: &BTreeMap<String, String>) -> String {
    let mut output = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        output.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            output.push_str(&rest[start..]);
            return output;
        };
        let between = &after[..end];
        if let Some(nested_open) = between.find('{') {
            output.push_str(&rest[start..start + 1 + nested_open]);
            rest = &after[nested_open..];
            continue;
        }
        match vars.get(between) {
            Some(val) => output.push_str(val),
            None => output.push_str(&rest[start..start + 1 + end + 1]),
        }
        rest = &after[end + 1..];
    }
    output.push_str(rest);
    output
}

#[cfg(test)]
mod tests {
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
        fs::create_dir_all(&dir).map_err(|source| io_err(&dir, source))?;
        let zip_path = dir.join("installer.jar");
        let work_dir = dir.join("work");
        let res = (|| -> Result<()> {
            let file = File::create(&zip_path).map_err(|source| io_err(&zip_path, source))?;
            let mut writer = ZipWriter::new(file);
            for name in ["data/a.bin", "data/b.bin", "data/c.bin"] {
                writer
                    .start_file(name, SimpleFileOptions::default())
                    .map_err(|e| CoreError::InvalidMetadata {
                        detail: e.to_string(),
                    })?;
                writer
                    .write_all(b"12345678")
                    .map_err(|source| io_err(&zip_path, source))?;
            }
            writer.finish().map_err(|e| CoreError::InvalidMetadata {
                detail: e.to_string(),
            })?;
            let profile = InstallProfile::from_json_str(
                r#"{"data":{"A":{"client":"/data/a.bin"},"B":{"client":"/data/b.bin"},"C":{"client":"/data/c.bin"}}}"#,
            )?;
            let mut archive = ZipArchive::new(
                File::open(&zip_path).map_err(|s| io_err(&zip_path, s))?,
            )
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
}
