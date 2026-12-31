//! 本地 Minecraft 客户端 `.jar` 盔甲、纹饰与物品图标资产的动态发现、跨版本提取与缓存。

mod discovery;
mod extract;

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::{LauncherPaths, StorageLayout};
use crate::error::{CoreError, Result};
use crate::sys::fs::write_text_atomic;

use self::discovery::{JarCandidate, discover_jar_candidates, sanitize_version_dir_name};
use self::extract::extract_catalog_from_jar;

/// 本地盔甲资产缓存索引结构版本号（结构或提取布局变更时递增以自动失效旧缓存）。
pub const ARMOR_CATALOG_SCHEMA_VERSION: u32 = 4;

/// 盔甲资产缓存子目录名（位于 `<cache_dir>/armor_preview/`）。
const ARMOR_PREVIEW_CACHE_DIR_NAME: &str = "armor_preview";

/// 缓存元数据索引文件名。
const CATALOG_META_FILE_NAME: &str = "catalog_meta.json";

/// 本地已提取的盔甲、纹饰与物品图标资产目录清单。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArmorCatalog {
    /// 提取来源的 Minecraft 版本 ID（如 `"1.21.4"`）。
    pub source_version: String,
    /// 本版本对应的本地提取缓存根目录。
    pub cache_dir: PathBuf,
    /// 纹饰基础灰度调色板路径（`trim_palette.png`）。
    pub trim_base_palette: Option<PathBuf>,
    /// 已发现并提取的盔甲材质列表（按原版阶梯优先、未知新材质字母序追加）。
    pub materials: Vec<ArmorMaterialEntry>,
    /// 已发现并提取的盔甲纹饰图案列表（按字母序排序）。
    pub trim_patterns: Vec<ArmorTrimPatternEntry>,
    /// 已发现并提取的盔甲纹饰材料列表（按字母序排序）。
    pub trim_materials: Vec<ArmorTrimMaterialEntry>,
}

/// 单个盔甲材质的本地贴图与槽位图标条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArmorMaterialEntry {
    /// 规范化材质 ID（如 `"leather"`、`"diamond"`、`"turtle"` 或新版本自动发现的 ID）。
    pub id: String,
    /// 外层盔甲贴图路径（头盔/胸甲/靴子）。
    pub layer1_path: Option<PathBuf>,
    /// 外层不染色覆层贴图路径（如皮革）。
    pub layer1_overlay_path: Option<PathBuf>,
    /// 内层护腿贴图路径。
    pub layer2_path: Option<PathBuf>,
    /// 内层不染色覆层贴图路径（如皮革护腿）。
    pub layer2_overlay_path: Option<PathBuf>,
    /// 是否仅头盔可用（无 Layer 2 且仅头盔部位生效，如 `turtle`）。
    pub helmet_only: bool,
    /// 是否支持自定义染色（如 `leather`）。
    pub dyeable: bool,
    /// 按 `[Helmet, Chestplate, Leggings, Boots]` 顺序排列的 16x16 物品图标路径。
    pub slot_icons: [Option<PathBuf>; 4],
}

/// 单个盔甲纹饰图案的灰度遮罩与锻造模板图标条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArmorTrimPatternEntry {
    /// 纹饰图案 ID（如 `"bolt"`、`"coast"`、`"dune"` 等）。
    pub id: String,
    /// 外层纹饰灰度遮罩路径（头盔/胸甲/靴子）。
    pub layer1_mask_path: PathBuf,
    /// 内层护腿纹饰灰度遮罩路径。
    pub layer2_mask_path: Option<PathBuf>,
    /// 对应锻造模板物品图标路径。
    pub icon_path: Option<PathBuf>,
}

/// 单个盔甲纹饰材料的调色板与矿锭/宝石图标条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArmorTrimMaterialEntry {
    /// 纹饰材料 ID（如 `"amethyst"`、`"diamond"`、`"resin"` 等）。
    pub id: String,
    /// 标准调色板 PNG 路径。
    pub palette_path: PathBuf,
    /// 同材质搭配时的深色调色板 PNG 路径（如 `diamond_darker.png`）。
    pub darker_palette_path: Option<PathBuf>,
    /// 对应矿锭或宝石物品图标路径。
    pub icon_path: Option<PathBuf>,
}

/// 磁盘持久化的缓存指纹与清单包装结构。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ArmorCatalogMeta {
    schema_version: u32,
    jar_len: u64,
    jar_modified_unix_secs: u64,
    catalog: ArmorCatalog,
}

/// 从本地已安装的 Minecraft 客户端 `.jar` 加载缓存或提取盔甲与纹饰资产目录。
///
/// 扫描 `StorageLayout::new(&paths.data_dir).shared_versions_dir()` 下的版本客户端 `.jar`：
/// - 若 `preferred_version` 对应 `.jar` 存在且包含盔甲贴图，优先使用该版本；
/// - 否则按语义版本号降序（同分按修改时间降序）挑选最新可用版本；
/// - 若目标版本的磁盘缓存指纹与源 `.jar` 一致且关键文件齐全，直接返回缓存；
/// - 若本地没有任何包含盔甲贴图的客户端 `.jar`，返回 `Ok(None)`。
pub fn load_or_extract_armor_catalog(
    paths: &LauncherPaths,
    preferred_version: Option<&str>,
) -> Result<Option<ArmorCatalog>> {
    let versions_dir = StorageLayout::new(&paths.data_dir).shared_versions_dir();
    let candidates = discover_jar_candidates(&versions_dir, preferred_version);
    if candidates.is_empty() {
        return Ok(None);
    }

    let cache_root = paths.cache_dir.join(ARMOR_PREVIEW_CACHE_DIR_NAME);
    for candidate in &candidates {
        let safe_version = sanitize_version_dir_name(&candidate.version_id);
        let version_cache_dir = cache_root.join(safe_version);

        if let Some(cached) = try_load_valid_cache(candidate, &version_cache_dir) {
            return Ok(Some(cached));
        }

        if let Some(catalog) = extract_catalog_from_jar(
            &candidate.jar_path,
            &candidate.version_id,
            &version_cache_dir,
        )? {
            save_catalog_meta(candidate, &version_cache_dir, &catalog)?;
            return Ok(Some(catalog));
        }
    }

    Ok(None)
}

/// 安全读取已缓存的盔甲、纹饰或图标 PNG 原始字节。
///
/// 读取前会规范化路径并严格校验 `path` 位于 `catalog.cache_dir` 目录内部，
/// 防止越界读取任意本地文件，同时供上层 `silex-app` 无需直接接触 `std::fs`。
pub fn read_cached_armor_png(catalog: &ArmorCatalog, path: &Path) -> Result<Vec<u8>> {
    let canonical_root = fs::canonicalize(&catalog.cache_dir)
        .map_err(|source| CoreError::io(&catalog.cache_dir, source))?;
    let canonical_target = fs::canonicalize(path).map_err(|source| CoreError::io(path, source))?;

    if !canonical_target.starts_with(&canonical_root) || !canonical_target.is_file() {
        return Err(CoreError::InvalidConfig {
            detail: format!(
                "armor asset path '{}' is outside cache directory '{}'",
                path.display(),
                catalog.cache_dir.display()
            ),
        });
    }

    fs::read(&canonical_target).map_err(|source| CoreError::io(&canonical_target, source))
}

/// 尝试加载并校验与候选 `.jar` 指纹一致的磁盘缓存清单。
fn try_load_valid_cache(
    candidate: &JarCandidate,
    expected_cache_dir: &Path,
) -> Option<ArmorCatalog> {
    let meta_path = expected_cache_dir.join(CATALOG_META_FILE_NAME);
    let raw = fs::read_to_string(&meta_path).ok()?;
    let meta: ArmorCatalogMeta = serde_json::from_str(&raw).ok()?;

    if meta.schema_version != ARMOR_CATALOG_SCHEMA_VERSION
        || meta.jar_len != candidate.file_len
        || meta.jar_modified_unix_secs != candidate.modified_unix_secs
        || meta.catalog.source_version != candidate.version_id
        || meta.catalog.cache_dir != expected_cache_dir
        || meta.catalog.materials.is_empty()
    {
        return None;
    }

    if !validate_cached_files(&meta.catalog, expected_cache_dir) {
        return None;
    }

    Some(meta.catalog)
}

/// 校验清单引用的全部缓存文件均位于预期缓存目录内部且真实存在于磁盘。
fn validate_cached_files(catalog: &ArmorCatalog, cache_dir: &Path) -> bool {
    let is_valid = |path: &Path| path.starts_with(cache_dir) && path.is_file();

    if let Some(base_palette) = catalog.trim_base_palette.as_deref()
        && !is_valid(base_palette)
    {
        return false;
    }

    for mat in &catalog.materials {
        let paths = [
            mat.layer1_path.as_deref(),
            mat.layer1_overlay_path.as_deref(),
            mat.layer2_path.as_deref(),
            mat.layer2_overlay_path.as_deref(),
            mat.slot_icons[0].as_deref(),
            mat.slot_icons[1].as_deref(),
            mat.slot_icons[2].as_deref(),
            mat.slot_icons[3].as_deref(),
        ];
        if paths.into_iter().flatten().any(|p| !is_valid(p)) {
            return false;
        }
    }

    for pat in &catalog.trim_patterns {
        if !is_valid(&pat.layer1_mask_path) {
            return false;
        }
        if let Some(layer2) = pat.layer2_mask_path.as_deref()
            && !is_valid(layer2)
        {
            return false;
        }
        if let Some(icon) = pat.icon_path.as_deref()
            && !is_valid(icon)
        {
            return false;
        }
    }

    for trim_mat in &catalog.trim_materials {
        if !is_valid(&trim_mat.palette_path) {
            return false;
        }
        if let Some(darker) = trim_mat.darker_palette_path.as_deref()
            && !is_valid(darker)
        {
            return false;
        }
        if let Some(icon) = trim_mat.icon_path.as_deref()
            && !is_valid(icon)
        {
            return false;
        }
    }

    true
}

/// 将缓存指纹与资产清单以原子方式写入 `catalog_meta.json`。
fn save_catalog_meta(
    candidate: &JarCandidate,
    cache_dir: &Path,
    catalog: &ArmorCatalog,
) -> Result<()> {
    let meta = ArmorCatalogMeta {
        schema_version: ARMOR_CATALOG_SCHEMA_VERSION,
        jar_len: candidate.file_len,
        jar_modified_unix_secs: candidate.modified_unix_secs,
        catalog: catalog.clone(),
    };
    let json = serde_json::to_string_pretty(&meta).map_err(|err| CoreError::InvalidMetadata {
        detail: format!("failed to serialize armor catalog metadata: {err}"),
    })?;
    write_text_atomic(&cache_dir.join(CATALOG_META_FILE_NAME), &json)
}

#[cfg(test)]
#[path = "../../tests/unit/skin/armor.rs"]
mod tests;
