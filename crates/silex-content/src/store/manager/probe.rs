//! 外部游戏目录只读探测（PCL / HMCL / MultiMC / Prism / Modrinth App / 标准 `.minecraft`）。

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use silex_core::config::validate_safe_id;
use silex_core::instance::{LoaderKind, LoaderSpec};

use crate::error::{ContentError, Result};
use crate::store::manager::types::{
    ExternalDirProbe, ExternalLayoutKind, ExternalVersionCandidate,
};

/// 支持的自定义实例图标扩展名（小写）。
pub(super) const SUPPORTED_ICON_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif"];

/// 自定义实例图标体积上限（4 MiB）。
pub(super) const MAX_CUSTOM_ICON_BYTES: u64 = 4 * 1024 * 1024;

/// 只读探测外部游戏目录布局、Minecraft 版本、Mod Loader、游戏数据根目录与可选自定义图标。
///
/// 按明确度从高到低依次探测：
/// 1. MultiMC / Prism Launcher 实例目录（`mmc-pack.json`）；
/// 2. Modrinth App 实例目录（`profile.json`）；
/// 3. PCL / HMCL 独立版本目录（`<dir_name>.json` 或唯一有效版本 JSON）；
/// 4. 标准 `.minecraft` 根目录（含 `versions/`，按有效版本数量返回单候选或多候选列表）；
/// 5. 其余无法识别的目录返回 [`ExternalDirProbe::Unrecognized`]。
pub fn probe_external_directory(dir: &Path) -> Result<ExternalDirProbe> {
    if !dir.is_dir() {
        return Err(ContentError::Io {
            path: dir.to_path_buf(),
            source: std::io::Error::new(
                ErrorKind::NotFound,
                "external source directory does not exist",
            ),
        });
    }

    if let Some(candidate) = probe_multimc_or_prism(dir) {
        return Ok(ExternalDirProbe::Single {
            layout: ExternalLayoutKind::MultiMcOrPrism,
            candidate,
        });
    }

    if let Some(candidate) = probe_modrinth_app(dir) {
        return Ok(ExternalDirProbe::Single {
            layout: ExternalLayoutKind::ModrinthApp,
            candidate,
        });
    }

    if let Some(candidate) = probe_pcl_or_hmcl_version_dir(dir) {
        return Ok(ExternalDirProbe::Single {
            layout: ExternalLayoutKind::PclOrHmclVersionDir,
            candidate,
        });
    }

    if dir.join("versions").is_dir() {
        let mut candidates = probe_standard_minecraft_versions(dir);
        candidates.sort_by(|a, b| a.id.cmp(&b.id));
        if candidates.is_empty() {
            return Ok(ExternalDirProbe::Unrecognized);
        }
        if candidates.len() == 1
            && let Some(candidate) = candidates.pop()
        {
            return Ok(ExternalDirProbe::Single {
                layout: ExternalLayoutKind::StandardMinecraft,
                candidate,
            });
        }
        return Ok(ExternalDirProbe::MultipleVersions {
            layout: ExternalLayoutKind::StandardMinecraft,
            candidates,
        });
    }

    Ok(ExternalDirProbe::Unrecognized)
}

/// 校验文件路径是否为受支持且在体积限制内的图标文件，并返回规范小写扩展名。
pub(super) fn validate_icon_file(path: &Path) -> Option<&'static str> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_CUSTOM_ICON_BYTES {
        return None;
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    SUPPORTED_ICON_EXTENSIONS
        .iter()
        .copied()
        .find(|allowed| *allowed == ext)
}

/// 从目录路径提取非空目录名作为回退标识或建议名称。
fn dir_display_name(dir: &Path) -> String {
    dir.file_name()
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Imported Instance")
        .to_owned()
}

/// 在目录中查找标准命名的自定义图标文件（支持可选文件名主干，如 `iconKey`）。
fn find_custom_icon(dir: &Path, extra_stem: Option<&str>) -> Option<PathBuf> {
    if let Some(stem) = extra_stem.map(str::trim).filter(|s| !s.is_empty()) {
        let direct = dir.join(stem);
        if validate_icon_file(&direct).is_some() {
            return Some(direct);
        }
        for ext in SUPPORTED_ICON_EXTENSIONS {
            let candidate = dir.join(format!("{stem}.{ext}"));
            if validate_icon_file(&candidate).is_some() {
                return Some(candidate);
            }
        }
    }

    for ext in SUPPORTED_ICON_EXTENSIONS {
        let candidate = dir.join(format!("icon.{ext}"));
        if validate_icon_file(&candidate).is_some() {
            return Some(candidate);
        }
    }

    // PCL 版本目录可选自定义图标位置
    let pcl_logo = dir.join("PCL").join("Logo.png");
    if validate_icon_file(&pcl_logo).is_some() {
        return Some(pcl_logo);
    }

    None
}

#[derive(Deserialize)]
struct MmcPackFile {
    #[serde(default)]
    components: Vec<MmcComponent>,
}

#[derive(Deserialize)]
struct MmcComponent {
    #[serde(default)]
    uid: String,
    #[serde(default)]
    version: String,
}

/// 探测 MultiMC / Prism Launcher 实例目录（`mmc-pack.json` + 可选 `instance.cfg`）。
fn probe_multimc_or_prism(dir: &Path) -> Option<ExternalVersionCandidate> {
    let pack_path = dir.join("mmc-pack.json");
    if !pack_path.is_file() {
        return None;
    }
    let raw = fs::read_to_string(&pack_path).ok()?;
    let pack: MmcPackFile = serde_json::from_str(&raw).ok()?;

    let mut mc_version: Option<String> = None;
    let mut primary_loader: Option<(LoaderKind, String)> = None;
    let mut optifine_ver: Option<String> = None;

    for comp in pack.components {
        let uid = comp.uid.trim();
        let ver = comp.version.trim();
        if ver.is_empty() {
            continue;
        }
        match uid {
            "net.minecraft" => mc_version = Some(ver.to_owned()),
            "net.fabricmc.fabric-loader" => {
                primary_loader = Some((LoaderKind::Fabric, ver.to_owned()));
            }
            "net.neoforged" => {
                primary_loader = Some((LoaderKind::NeoForge, ver.to_owned()));
            }
            "net.minecraftforge" => {
                primary_loader = Some((LoaderKind::Forge, ver.to_owned()));
            }
            "optifine.OptiFine" | "net.optifine" => {
                optifine_ver = Some(ver.to_owned());
            }
            _ => {}
        }
    }

    let mc_version = mc_version?;
    validate_safe_id("mc_version", &mc_version).ok()?;

    let loader = match primary_loader {
        Some((kind, ver)) => LoaderSpec::new(kind, ver),
        None => match optifine_ver {
            Some(ver) => LoaderSpec::new(LoaderKind::OptiFine, ver),
            None => LoaderSpec::vanilla(),
        },
    };

    let (cfg_name, cfg_icon_key) = parse_instance_cfg(&dir.join("instance.cfg"));
    let dir_name = dir_display_name(dir);
    let suggested_name = cfg_name.unwrap_or_else(|| dir_name.clone());

    let game_dir = if dir.join(".minecraft").is_dir() {
        dir.join(".minecraft")
    } else if dir.join("minecraft").is_dir() {
        dir.join("minecraft")
    } else {
        dir.to_path_buf()
    };

    let icon_path = find_custom_icon(dir, cfg_icon_key.as_deref())
        .or_else(|| find_custom_icon(&game_dir, None));

    Some(ExternalVersionCandidate {
        id: dir_name,
        suggested_name,
        mc_version,
        loader,
        game_dir,
        icon_path,
    })
}

/// 解析 MultiMC / Prism 的 `instance.cfg`（INI key=value），提取可选 `name` 与 `iconKey`。
fn parse_instance_cfg(path: &Path) -> (Option<String>, Option<String>) {
    let Ok(raw) = fs::read_to_string(path) else {
        return (None, None);
    };
    let mut name = None;
    let mut icon_key = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if val.is_empty() {
            continue;
        }
        if key == "name" {
            name = Some(val.to_owned());
        } else if key == "iconKey" {
            icon_key = Some(val.to_owned());
        }
    }
    (name, icon_key)
}

#[derive(Deserialize)]
struct ModrinthProfileFile {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    game_version: Option<String>,
    #[serde(default)]
    loader: Option<String>,
    #[serde(default)]
    loader_version: Option<String>,
    #[serde(default)]
    icon_path: Option<String>,
}

/// 探测 Modrinth App 实例目录（`profile.json`）。
fn probe_modrinth_app(dir: &Path) -> Option<ExternalVersionCandidate> {
    let profile_path = dir.join("profile.json");
    if !profile_path.is_file() {
        return None;
    }
    let raw = fs::read_to_string(&profile_path).ok()?;
    let profile: ModrinthProfileFile = serde_json::from_str(&raw).ok()?;

    let mc_version = profile
        .game_version
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();
    validate_safe_id("mc_version", &mc_version).ok()?;

    let loader_kind = match profile
        .loader
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        None | Some("" | "vanilla") => LoaderKind::Vanilla,
        Some("fabric") => LoaderKind::Fabric,
        Some("neoforge") => LoaderKind::NeoForge,
        Some("forge") => LoaderKind::Forge,
        Some("optifine") => LoaderKind::OptiFine,
        // 不在支持列表内的加载器（如 quilt）不伪装为原版，直接拒绝识别
        Some(_) => return None,
    };

    let loader = if loader_kind == LoaderKind::Vanilla {
        LoaderSpec::vanilla()
    } else {
        let ver = profile
            .loader_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())?;
        LoaderSpec::new(loader_kind, ver)
    };

    let dir_name = dir_display_name(dir);
    let suggested_name = profile
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| dir_name.clone());

    let icon_path = profile
        .icon_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|raw_icon| {
            let p = PathBuf::from(raw_icon);
            let resolved = if p.is_absolute() { p } else { dir.join(p) };
            validate_icon_file(&resolved).map(|_| resolved)
        })
        .or_else(|| find_custom_icon(dir, None));

    Some(ExternalVersionCandidate {
        id: dir_name,
        suggested_name,
        mc_version,
        loader,
        game_dir: dir.to_path_buf(),
        icon_path,
    })
}

/// 探测 PCL / HMCL 单版本隔离目录（`<dir_name>.json` 或目录内唯一有效版本 JSON）。
fn probe_pcl_or_hmcl_version_dir(dir: &Path) -> Option<ExternalVersionCandidate> {
    let dir_name = dir_display_name(dir);
    let json_path = find_version_json_in_dir(dir, &dir_name)?;
    let (mc_version, loader) = parse_version_json(&json_path)?;
    let icon_path = find_custom_icon(dir, None);

    Some(ExternalVersionCandidate {
        id: dir_name.clone(),
        suggested_name: dir_name,
        mc_version,
        loader,
        game_dir: dir.to_path_buf(),
        icon_path,
    })
}

/// 扫描标准 `.minecraft` 目录下的 `versions/*` 子目录，返回全部有效版本候选。
fn probe_standard_minecraft_versions(root_dir: &Path) -> Vec<ExternalVersionCandidate> {
    let versions_dir = root_dir.join("versions");
    let Ok(entries) = fs::read_dir(&versions_dir) else {
        return Vec::new();
    };

    let mut candidates = Vec::new();
    for entry in entries.flatten() {
        let ver_dir = entry.path();
        if !ver_dir.is_dir() {
            continue;
        }
        let Some(ver_name) = ver_dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(json_path) = find_version_json_in_dir(&ver_dir, ver_name) else {
            continue;
        };
        let Some((mc_version, loader)) = parse_version_json(&json_path) else {
            continue;
        };

        let is_isolated = has_isolated_game_data(&ver_dir);
        let game_dir = if is_isolated {
            ver_dir.clone()
        } else {
            root_dir.to_path_buf()
        };
        let icon_path =
            find_custom_icon(&ver_dir, None).or_else(|| find_custom_icon(root_dir, None));

        candidates.push(ExternalVersionCandidate {
            id: ver_name.to_owned(),
            suggested_name: ver_name.to_owned(),
            mc_version,
            loader,
            game_dir,
            icon_path,
        });
    }
    candidates
}

/// 判断版本子目录是否包含独立隔离的游戏数据（`mods/`、`saves/`、`config/` 或 `options.txt`）。
fn has_isolated_game_data(ver_dir: &Path) -> bool {
    ver_dir.join("mods").is_dir()
        || ver_dir.join("saves").is_dir()
        || ver_dir.join("config").is_dir()
        || ver_dir.join("options.txt").is_file()
}

/// 在版本目录内定位版本 JSON：优先 `<dir_name>.json`，否则检查目录内唯一的顶层 `.json` 文件。
fn find_version_json_in_dir(dir: &Path, dir_name: &str) -> Option<PathBuf> {
    let named = dir.join(format!("{dir_name}.json"));
    if named.is_file() {
        return Some(named);
    }

    let entries = fs::read_dir(dir).ok()?;
    let mut json_files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            json_files.push(path);
        }
    }
    if json_files.len() == 1 {
        json_files.into_iter().next()
    } else {
        None
    }
}

#[derive(Deserialize)]
struct VersionJsonMeta {
    #[serde(default)]
    id: Option<String>,
    #[serde(default, rename = "inheritsFrom")]
    inherits_from: Option<String>,
    #[serde(default)]
    jar: Option<String>,
    #[serde(default, rename = "mainClass")]
    main_class: Option<String>,
    #[serde(default, rename = "assetIndex")]
    asset_index: Option<serde_json::Value>,
    #[serde(default)]
    libraries: Vec<VersionLibraryEntry>,
    #[serde(default)]
    patches: Vec<HmclPatchEntry>,
}

#[derive(Deserialize)]
struct VersionLibraryEntry {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct HmclPatchEntry {
    #[serde(default)]
    id: String,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    libraries: Vec<VersionLibraryEntry>,
}

/// 解析 Minecraft / PCL / HMCL 版本 JSON，提取 `(mc_version, LoaderSpec)`。
fn parse_version_json(json_path: &Path) -> Option<(String, LoaderSpec)> {
    let raw = fs::read_to_string(json_path).ok()?;
    let meta: VersionJsonMeta = serde_json::from_str(&raw).ok()?;

    // 确认该 JSON 确实具备 Minecraft 版本清单结构，避免误把普通配置文件识别为版本
    let looks_like_mc_version = meta.main_class.is_some()
        || meta.inherits_from.is_some()
        || meta.asset_index.is_some()
        || !meta.libraries.is_empty()
        || !meta.patches.is_empty();
    if !looks_like_mc_version {
        return None;
    }

    let mut mc_version: Option<String> = None;
    let mut primary_loader: Option<(LoaderKind, String)> = None;
    let mut optifine_ver: Option<String> = None;

    // 1. 优先解析 HMCL patches[]
    for patch in &meta.patches {
        let patch_id = patch.id.trim().to_ascii_lowercase();
        let patch_ver = patch
            .version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        match (patch_id.as_str(), patch_ver) {
            ("game", Some(ver)) => mc_version = Some(ver.to_owned()),
            ("fabric", Some(ver)) => {
                primary_loader = Some((LoaderKind::Fabric, ver.to_owned()));
            }
            ("neoforge", Some(ver)) => {
                primary_loader = Some((LoaderKind::NeoForge, ver.to_owned()));
            }
            ("forge", Some(ver)) => {
                primary_loader = Some((LoaderKind::Forge, ver.to_owned()));
            }
            ("optifine", Some(ver)) => {
                optifine_ver = Some(ver.to_owned());
            }
            _ => {}
        }
    }

    // 2. 回退解析标准 / PCL 字段提取 MC 原版版本号
    if mc_version.is_none() {
        mc_version = meta
            .inherits_from
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| meta.jar.as_deref().map(str::trim).filter(|s| !s.is_empty()))
            .or_else(|| meta.id.as_deref().map(str::trim).filter(|s| !s.is_empty()))
            .map(str::to_owned);
    }

    let mc_version = mc_version?;
    validate_safe_id("mc_version", &mc_version).ok()?;

    // 3. 若 patches 未给出主加载器，扫描顶层及 patches 内的 libraries Maven 坐标
    if primary_loader.is_none() {
        let all_libs = meta
            .libraries
            .iter()
            .chain(meta.patches.iter().flat_map(|p| p.libraries.iter()));
        for lib in all_libs {
            let Some(coord) = lib.name.as_deref() else {
                continue;
            };
            if let Some((kind, ver)) = parse_loader_from_maven(coord, &mc_version) {
                if kind == LoaderKind::OptiFine {
                    if optifine_ver.is_none() {
                        optifine_ver = Some(ver);
                    }
                } else {
                    primary_loader = Some((kind, ver));
                    break;
                }
            }
        }
    }

    let loader = match primary_loader {
        Some((kind, ver)) => {
            let normalized = if kind == LoaderKind::Forge {
                normalize_forge_version(&ver, &mc_version)
            } else {
                ver
            };
            LoaderSpec::new(kind, normalized)
        }
        None => match optifine_ver {
            Some(ver) => LoaderSpec::new(
                LoaderKind::OptiFine,
                normalize_optifine_version(&ver, &mc_version),
            ),
            None => LoaderSpec::vanilla(),
        },
    };

    Some((mc_version, loader))
}

/// 从 Maven 坐标（`group:artifact:version[:classifier]`）识别 Mod Loader 类型与版本号。
fn parse_loader_from_maven(coord: &str, mc_version: &str) -> Option<(LoaderKind, String)> {
    let mut parts = coord.trim().split(':');
    let group = parts.next()?;
    let artifact = parts.next()?;
    let raw_ver = parts.next()?.trim();
    if raw_ver.is_empty() {
        return None;
    }
    // 去除可能附带的 `@jar` 后缀
    let version = raw_ver.split('@').next().unwrap_or(raw_ver).trim();
    if version.is_empty() {
        return None;
    }

    match (group, artifact) {
        ("net.fabricmc", "fabric-loader") => Some((LoaderKind::Fabric, version.to_owned())),
        ("net.neoforged", "neoforge") => Some((LoaderKind::NeoForge, version.to_owned())),
        ("net.minecraftforge", "forge") => Some((
            LoaderKind::Forge,
            normalize_forge_version(version, mc_version),
        )),
        ("optifine", "OptiFine") => Some((
            LoaderKind::OptiFine,
            normalize_optifine_version(version, mc_version),
        )),
        _ => None,
    }
}

/// 将 Forge 复合版本号（如 `1.20.1-47.3.0`）规范化为纯 Forge 版本号（`47.3.0`）。
fn normalize_forge_version(raw: &str, mc_version: &str) -> String {
    let prefix = format!("{mc_version}-");
    let stripped = raw.strip_prefix(&prefix).unwrap_or(raw);
    let suffix = format!("-{mc_version}");
    stripped
        .strip_suffix(&suffix)
        .unwrap_or(stripped)
        .to_owned()
}

/// 将 OptiFine 复合版本号（如 `1.20.4_HD_U_I7`）规范化为纯补丁版本（`HD_U_I7`）。
fn normalize_optifine_version(raw: &str, mc_version: &str) -> String {
    let prefix = format!("{mc_version}_");
    raw.strip_prefix(&prefix).unwrap_or(raw).to_owned()
}
