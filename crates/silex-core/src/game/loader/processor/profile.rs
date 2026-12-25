//! `install_profile.json` 模型、防 Zip Slip 安全解压、变量展开与 JAR `Main-Class` 解析。

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::game::loader::io_err;
use crate::minecraft::Library;
use crate::minecraft::maven::MavenCoordinate;

/// 归档内文本元数据读取上限（16 MiB）。
pub(crate) const MAX_ARCHIVE_TEXT_BYTES: u64 = 16 * 1024 * 1024;
/// 归档内单个文件安全提取上限（128 MiB）。
pub(crate) const MAX_ARCHIVE_ENTRY_BYTES: u64 = 128 * 1024 * 1024;
/// 单个安装器归档内累计安全提取预算（512 MiB），防范多条目解压炸弹。
pub(crate) const MAX_ARCHIVE_TOTAL_BYTES: u64 = 512 * 1024 * 1024;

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

/// 校验并安全拼接归档相对路径，严防 Zip Slip、绝对路径、盘符冒号与控制字符。
pub(crate) fn join_safe_relative_path(root: &Path, raw_rel: &str) -> Result<PathBuf> {
    let trimmed = raw_rel.strip_prefix('/').unwrap_or(raw_rel);
    if trimmed.is_empty()
        || trimmed.ends_with('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed.chars().any(char::is_control)
    {
        return Err(CoreError::InvalidMetadata {
            detail: format!("unsafe archive relative path '{raw_rel}'"),
        });
    }
    let mut out = root.to_path_buf();
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.contains(':') {
            return Err(CoreError::InvalidMetadata {
                detail: format!("unsafe archive path segment '{seg}' in '{raw_rel}'"),
            });
        }
        out.push(seg);
    }
    Ok(out)
}

/// 从 ZIP 归档读取 UTF-8 文本条目（带大小上限保护）。
pub(crate) fn read_zip_entry_string(
    archive: &mut ZipArchive<File>,
    entry_name: &str,
) -> Result<String> {
    let normalized = entry_name.strip_prefix('/').unwrap_or(entry_name);
    let _ = join_safe_relative_path(Path::new("zip_root"), normalized)?;
    let entry = archive
        .by_name(normalized)
        .map_err(|err| CoreError::InvalidMetadata {
            detail: format!("archive entry '{normalized}' not found: {err}"),
        })?;
    if entry.size() > MAX_ARCHIVE_TEXT_BYTES {
        return Err(CoreError::InvalidMetadata {
            detail: format!("archive entry '{normalized}' exceeds text size limit"),
        });
    }
    let mut buf = String::new();
    entry
        .take(MAX_ARCHIVE_TEXT_BYTES + 1)
        .read_to_string(&mut buf)
        .map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to read archive entry '{normalized}': {err}"),
        })?;
    if buf.len() as u64 > MAX_ARCHIVE_TEXT_BYTES {
        return Err(CoreError::InvalidMetadata {
            detail: format!("archive entry '{normalized}' exceeded max decoded size"),
        });
    }
    Ok(buf)
}

/// 安全解压安装器 JAR 内 `maven/...` 预置依赖至 `libraries_dir`，返回所有落盘路径（含累计解压预算）。
pub(crate) fn extract_embedded_maven_paths(
    archive: &mut ZipArchive<File>,
    libraries_dir: &Path,
) -> Result<Vec<PathBuf>> {
    let mut extracted = Vec::new();
    let mut total_bytes = 0u64;
    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|err| CoreError::InvalidMetadata {
                detail: format!("failed to read zip entry at index {idx}: {err}"),
            })?;
        let name = entry.name().to_owned();
        if entry.is_dir() || !name.starts_with("maven/") {
            continue;
        }
        let rel = match name.strip_prefix("maven/") {
            Some(rest) if !rest.is_empty() => rest,
            _ => continue,
        };
        let target = join_safe_relative_path(libraries_dir, rel)?;
        let written = copy_zip_entry_to_file(&mut entry, &target)?;
        total_bytes = total_bytes.saturating_add(written);
        if total_bytes > MAX_ARCHIVE_TOTAL_BYTES {
            let _ = fs::remove_file(&target);
            return Err(CoreError::InvalidMetadata {
                detail: "installer archive exceeded cumulative extraction size limit".to_owned(),
            });
        }
        extracted.push(target);
    }
    Ok(extracted)
}

/// 安全解压安装器 JAR 内 `maven/...` 预置依赖至 `libraries_dir`。
pub fn extract_embedded_maven_files(
    archive: &mut ZipArchive<File>,
    libraries_dir: &Path,
) -> Result<usize> {
    Ok(extract_embedded_maven_paths(archive, libraries_dir)?.len())
}

/// 构建处理器变量替换映射，并按需将 `/data/...` 归档资源安全解压至 `work_dir`。
pub(crate) fn resolve_data_map(
    profile: &InstallProfile,
    archive: &mut ZipArchive<File>,
    work_dir: &Path,
    builtins: &BuiltinDataVars<'_>,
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
            copy_zip_entry_to_file(&mut entry, &target)?;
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

/// 按 JAR Manifest 规范折叠续行并提取 `Main-Class` 字段。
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
            if !trimmed.is_empty() && !trimmed.chars().any(char::is_whitespace) {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

/// 安全将 ZIP 条目流式写入目标文件（带大小上限保护），返回实际写入字节数。
pub(crate) fn copy_zip_entry_to_file<R: Read>(entry: &mut R, target: &Path) -> Result<u64> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|source| io_err(parent, source))?;
    }
    let mut out = File::create(target).map_err(|source| io_err(target, source))?;
    let copied = io::copy(&mut entry.take(MAX_ARCHIVE_ENTRY_BYTES + 1), &mut out)
        .map_err(|source| io_err(target, source))?;
    if copied > MAX_ARCHIVE_ENTRY_BYTES {
        let _ = fs::remove_file(target);
        return Err(CoreError::InvalidMetadata {
            detail: format!(
                "archive entry exceeded max extraction size at '{}'",
                target.display()
            ),
        });
    }
    out.sync_all().map_err(|source| io_err(target, source))?;
    Ok(copied)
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

/// 单遍替换 `{KEY}` 模板变量，避免替换值自身触发二次展开。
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
        let key = &after[..end];
        match vars.get(key) {
            Some(val) => output.push_str(val),
            None => output.push_str(&rest[start..start + 1 + end + 1]),
        }
        rest = &after[end + 1..];
    }
    output.push_str(rest);
    output
}
