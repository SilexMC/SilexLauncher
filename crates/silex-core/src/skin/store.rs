//! 本地皮肤库持久化存储（`skins.json` + 内容寻址 `.png` 纹理仓）。

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use silex_skin::SkinTexture;
use uuid::Uuid;

use crate::config::LauncherPaths;
use crate::error::{CoreError, Result};
use crate::skin::model::{
    SKIN_LIBRARY_SCHEMA_VERSION, SavedArmorLoadout, SavedSkin, SkinLibraryIndex, SkinModelVariant,
};
use crate::sys::fs::{backup_corrupted_file, write_bytes_atomic, write_text_atomic};

/// 导入皮肤结果，区分新导入与内容哈希去重命中。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportSkinOutcome {
    /// 对应皮肤记录。
    pub skin: SavedSkin,
    /// `true` 表示已存在同内容皮肤（已复用），`false` 表示新导入。
    pub deduplicated: bool,
}

/// 本地 3D 皮肤库持久化存储管理器。
///
/// 目录布局：
/// - `<skins_dir>/skins.json`：皮肤元数据索引；
/// - `<skins_dir>/textures/<sha256>.png`：按内容 SHA-256 寻址的原始皮肤 PNG 文件。
#[derive(Debug, Clone)]
pub struct SkinStore {
    root_dir: PathBuf,
}

impl SkinStore {
    /// 基于指定皮肤目录构造存储管理器。
    #[must_use]
    pub fn new(root_dir: PathBuf) -> Self {
        Self { root_dir }
    }

    /// 从启动器标准路径构造存储管理器。
    #[must_use]
    pub fn from_paths(paths: &LauncherPaths) -> Self {
        Self::new(paths.skins_dir())
    }

    /// 返回皮肤索引文件路径（`<skins_dir>/skins.json`）。
    #[must_use]
    pub fn index_path(&self) -> PathBuf {
        self.root_dir.join("skins.json")
    }

    /// 返回原始纹理存储目录（`<skins_dir>/textures`）。
    #[must_use]
    pub fn textures_dir(&self) -> PathBuf {
        self.root_dir.join("textures")
    }

    /// 返回指定内容哈希对应的原始 PNG 路径。
    #[must_use]
    pub fn texture_path(&self, sha256: &str) -> PathBuf {
        self.textures_dir().join(format!("{sha256}.png"))
    }

    /// 加载本地皮肤索引；缺失时返回空列表，损坏时自动备份并回退空列表。
    pub fn load_skins(&self) -> Result<Vec<SavedSkin>> {
        let mut index = self.load_index()?;
        strip_legacy_builtins(&mut index.skins);
        Ok(index.skins)
    }

    /// 校验原始 PNG 字节并导入本地皮肤库。
    ///
    /// 底层磁盘纹理文件按 SHA-256 复用（避免重名与重复占盘）；列表层面每次导入均创建独立卡片，
    /// 便于对同一皮肤配置不同的 Classic/Slim 变体或预设名称。
    pub fn import_png_bytes(
        &self,
        name: impl Into<String>,
        png_bytes: &[u8],
        variant: SkinModelVariant,
    ) -> Result<ImportSkinOutcome> {
        self.store_png_bytes_inner(name, png_bytes, variant, false)
    }

    /// 校验原始 PNG 字节并基于手臂 UV 自动探测 Classic/Slim 变体后导入本地皮肤库。
    pub fn import_png_bytes_auto(
        &self,
        name: impl Into<String>,
        png_bytes: &[u8],
    ) -> Result<ImportSkinOutcome> {
        let validated = SkinTexture::from_image_bytes(png_bytes)?;
        let variant = SkinModelVariant::from(validated.detect_variant());
        self.store_png_bytes_validated(name, png_bytes, variant, false)
    }

    /// 同步账号当前皮肤到本地衣柜（若衣柜中已存在相同内容哈希的自定义皮肤则直接复用）。
    pub fn sync_account_skin_bytes(
        &self,
        name: impl Into<String>,
        png_bytes: &[u8],
        variant: SkinModelVariant,
    ) -> Result<ImportSkinOutcome> {
        self.store_png_bytes_inner(name, png_bytes, variant, true)
    }

    fn store_png_bytes_inner(
        &self,
        name: impl Into<String>,
        png_bytes: &[u8],
        variant: SkinModelVariant,
        deduplicate_entry: bool,
    ) -> Result<ImportSkinOutcome> {
        // 先严格解码并校验 Minecraft 皮肤尺寸规范
        let _validated = SkinTexture::from_image_bytes(png_bytes)?;
        self.store_png_bytes_validated(name, png_bytes, variant, deduplicate_entry)
    }

    fn store_png_bytes_validated(
        &self,
        name: impl Into<String>,
        png_bytes: &[u8],
        variant: SkinModelVariant,
        deduplicate_entry: bool,
    ) -> Result<ImportSkinOutcome> {
        let sha256 = sha256_hex(png_bytes);
        let tex_path = self.texture_path(&sha256);
        if !tex_path.is_file() {
            write_bytes_atomic(&tex_path, png_bytes)?;
        }

        let mut index = self.load_index()?;
        strip_legacy_builtins(&mut index.skins);

        if deduplicate_entry
            && let Some(pos) = index.skins.iter().position(|skin| skin.sha256 == sha256)
        {
            if index.skins[pos].variant != variant {
                index.skins[pos].variant = variant;
                self.save_index(&mut index)?;
            }
            return Ok(ImportSkinOutcome {
                skin: index.skins.swap_remove(pos),
                deduplicated: true,
            });
        }

        let saved = SavedSkin {
            id: Uuid::new_v4(),
            name: sanitize_skin_name(&name.into()),
            sha256,
            variant,
            created_at_ms: now_unix_ms(),
            armor_loadout: None,
        };
        index.skins.insert(0, saved);
        self.save_index(&mut index)?;

        Ok(ImportSkinOutcome {
            skin: index.skins.remove(0),
            deduplicated: false,
        })
    }

    /// 读取指定皮肤对应的原始 PNG 字节（供一键上传至正版/外置账号使用）。
    pub fn read_skin_png_bytes(&self, skin: &SavedSkin) -> Result<Vec<u8>> {
        let tex_path = self.texture_path(&skin.sha256);
        fs::read(&tex_path).map_err(|source| CoreError::Io {
            path: tex_path,
            source,
        })
    }

    /// 从磁盘 PNG 文件路径导入皮肤，默认以文件名（不含扩展名）作为皮肤名称。
    pub fn import_png_file(
        &self,
        path: &Path,
        variant: SkinModelVariant,
    ) -> Result<ImportSkinOutcome> {
        let bytes = fs::read(path).map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("Custom Skin")
            .to_string();
        self.import_png_bytes(name, &bytes, variant)
    }

    /// 从磁盘 PNG 文件路径导入皮肤并自动探测 Classic/Slim 变体，默认以文件名（不含扩展名）作为皮肤名称。
    pub fn import_png_file_auto(&self, path: &Path) -> Result<ImportSkinOutcome> {
        let bytes = fs::read(path).map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("Custom Skin")
            .to_string();
        self.import_png_bytes_auto(name, &bytes)
    }

    /// 更新指定皮肤的盔甲穿搭方案并原子写回索引；全空穿搭会自动规范化为 `None`。
    ///
    /// 找到对应皮肤并完成更新返回 `Ok(true)`，未找到对应皮肤返回 `Ok(false)`。
    pub fn set_armor_loadout(
        &self,
        skin_id: Uuid,
        loadout: Option<SavedArmorLoadout>,
    ) -> Result<bool> {
        let mut index = self.load_index()?;
        strip_legacy_builtins(&mut index.skins);

        let Some(skin) = index.skins.iter_mut().find(|skin| skin.id == skin_id) else {
            return Ok(false);
        };
        skin.armor_loadout = loadout.filter(|l| !l.is_empty());
        self.save_index(&mut index)?;
        Ok(true)
    }

    /// 更新指定皮肤的 Classic/Slim 模型变体并写回索引。
    pub fn set_variant(&self, id: Uuid, variant: SkinModelVariant) -> Result<Option<SavedSkin>> {
        let mut index = self.load_index()?;
        strip_legacy_builtins(&mut index.skins);

        let Some(pos) = index.skins.iter().position(|skin| skin.id == id) else {
            return Ok(None);
        };
        index.skins[pos].variant = variant;
        self.save_index(&mut index)?;
        Ok(Some(index.skins.swap_remove(pos)))
    }

    /// 重命名指定皮肤并写回索引（自动清理非法空白与超长字符）。
    pub fn rename_skin(&self, id: Uuid, name: impl Into<String>) -> Result<Option<SavedSkin>> {
        let mut index = self.load_index()?;
        strip_legacy_builtins(&mut index.skins);

        let Some(pos) = index.skins.iter().position(|skin| skin.id == id) else {
            return Ok(None);
        };
        index.skins[pos].name = sanitize_skin_name(&name.into());
        self.save_index(&mut index)?;
        Ok(Some(index.skins.swap_remove(pos)))
    }

    /// 删除皮肤记录。若无其他条目引用同一纹理哈希，同步清理磁盘 `.png`。
    pub fn delete_skin(&self, id: Uuid) -> Result<bool> {
        let mut index = self.load_index()?;
        strip_legacy_builtins(&mut index.skins);

        let Some(pos) = index.skins.iter().position(|skin| skin.id == id) else {
            return Ok(false);
        };

        let removed = index.skins.remove(pos);
        self.save_index(&mut index)?;

        let still_referenced = index.skins.iter().any(|skin| skin.sha256 == removed.sha256);
        if !still_referenced {
            let tex_path = self.texture_path(&removed.sha256);
            if let Err(err) = fs::remove_file(&tex_path)
                && err.kind() != ErrorKind::NotFound
            {
                return Err(CoreError::Io {
                    path: tex_path,
                    source: err,
                });
            }
        }

        Ok(true)
    }

    /// 加载指定皮肤记录对应的 `SkinTexture`。
    pub fn load_texture(&self, skin: &SavedSkin) -> Result<SkinTexture> {
        let tex_path = self.texture_path(&skin.sha256);
        let bytes = fs::read(&tex_path).map_err(|source| CoreError::Io {
            path: tex_path,
            source,
        })?;
        Ok(SkinTexture::from_image_bytes(&bytes)?)
    }

    fn load_index(&self) -> Result<SkinLibraryIndex> {
        let path = self.index_path();
        let raw = match fs::read_to_string(&path) {
            Ok(content) => content,
            Err(err) if err.kind() == ErrorKind::NotFound => {
                return Ok(SkinLibraryIndex::default());
            }
            Err(err) if err.kind() == ErrorKind::InvalidData => {
                if let Err(backup_err) = backup_corrupted_file(&path) {
                    tracing::warn!(
                        path = %path.display(),
                        error = %backup_err,
                        "备份损坏的皮肤库索引文件失败"
                    );
                }
                return Ok(SkinLibraryIndex::default());
            }
            Err(source) => return Err(CoreError::Io { path, source }),
        };

        match serde_json::from_str::<SkinLibraryIndex>(&raw) {
            Ok(index) => Ok(index),
            Err(parse_err) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %parse_err,
                    "皮肤库索引解析失败，准备备份损坏文件并重建"
                );
                if let Err(backup_err) = backup_corrupted_file(&path) {
                    tracing::warn!(
                        path = %path.display(),
                        error = %backup_err,
                        "备份损坏的皮肤库索引文件失败"
                    );
                }
                Ok(SkinLibraryIndex::default())
            }
        }
    }

    fn save_index(&self, index: &mut SkinLibraryIndex) -> Result<()> {
        index.version = SKIN_LIBRARY_SCHEMA_VERSION;
        let json =
            serde_json::to_string_pretty(index).map_err(|err| CoreError::InvalidMetadata {
                detail: format!("failed to serialize skin library index: {err}"),
            })?;
        write_text_atomic(&self.index_path(), &json)
    }
}

/// 过滤掉旧版索引中残留的内置虚拟皮肤占位条目（`builtin_*_v1`）。
fn strip_legacy_builtins(skins: &mut Vec<SavedSkin>) {
    skins.retain(|s| !s.sha256.starts_with("builtin_"));
}

fn sanitize_skin_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "Custom Skin".to_string();
    }
    trimmed.chars().take(48).collect()
}

fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
