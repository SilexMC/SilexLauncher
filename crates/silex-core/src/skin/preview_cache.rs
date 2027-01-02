//! 离线 3D 静态皮肤快照的磁盘 WebP 缓存管理器。

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use silex_skin::{
    ArmorComposeInput, ArmorOverlay, ArmorSlot, ArmorSlotRender, ArmorTexture,
    DEFAULT_LEATHER_COLOR, SNAPSHOT_RENDERER_VERSION, SnapshotConfig, compose_armor_texture,
    render_skin_snapshot_webp_with_armor,
};

use crate::config::LauncherPaths;
use crate::error::{CoreError, Result};
use crate::skin::armor::{ArmorCatalog, read_cached_armor_png};
use crate::skin::model::{SavedArmorLoadout, SavedArmorSlot, SavedSkin, SkinModelVariant};
use crate::skin::store::SkinStore;
use crate::sys::fs::write_bytes_atomic;

/// 静态快照中附魔盔甲流光的默认定格相位，使静态预览图也能呈现出柔和的紫光层次。
const SNAPSHOT_ENCHANT_GLINT_PHASE: f32 = 0.28;

/// 基于皮肤内容哈希、模型变体与渲染器版本计算稳定的预览缓存键（32 位十六进制）。
#[must_use]
pub fn compute_preview_cache_key(skin_sha256: &str, variant: SkinModelVariant) -> String {
    compute_preview_cache_key_with_armor(skin_sha256, variant, None)
}

/// 基于皮肤内容哈希、模型变体、渲染器版本与可选盔甲穿搭计算稳定的预览缓存键（32 位十六进制）。
///
/// 当 `armor_loadout` 为 `None` 或全空时，输出与 [`compute_preview_cache_key`] 完全一致。
#[must_use]
pub fn compute_preview_cache_key_with_armor(
    skin_sha256: &str,
    variant: SkinModelVariant,
    armor_loadout: Option<&SavedArmorLoadout>,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(skin_sha256.as_bytes());
    hasher.update(b":");
    hasher.update(variant.as_str().as_bytes());
    hasher.update(b":");
    hasher.update(SNAPSHOT_RENDERER_VERSION.as_bytes());
    if let Some(loadout) = armor_loadout.filter(|l| !l.is_empty()) {
        hasher.update(b":armor:");
        for slot in &loadout.slots {
            hash_armor_slot(&mut hasher, slot);
        }
    }
    let digest = hasher.finalize();
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(32);
    for &byte in &digest[..16] {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

/// 将单个盔甲槽位配置按稳定规范喂入哈希器。
fn hash_armor_slot(hasher: &mut Sha256, slot: &SavedArmorSlot) {
    hasher.update(slot.material_id.as_deref().unwrap_or("-").as_bytes());
    hasher.update(b"/");
    hasher.update(slot.trim_pattern_id.as_deref().unwrap_or("-").as_bytes());
    hasher.update(b"/");
    hasher.update(slot.trim_material_id.as_deref().unwrap_or("-").as_bytes());
    hasher.update(b"/");
    if let Some([r, g, b]) = slot.leather_color {
        hasher.update([r, g, b]);
    } else {
        hasher.update(b"-");
    }
    hasher.update(if slot.enchanted { b"/1;" } else { b"/0;" });
}

/// 3D 静态 WebP 皮肤缩略图磁盘缓存管理器（`<cache_dir>/skin_previews/<key>.webp`）。
#[derive(Debug, Clone)]
pub struct SkinPreviewCache {
    cache_dir: PathBuf,
}

impl SkinPreviewCache {
    /// 基于指定目录创建快照缓存管理器。
    #[must_use]
    pub fn new(cache_dir: PathBuf) -> Self {
        Self { cache_dir }
    }

    /// 从启动器标准路径构造快照缓存管理器。
    #[must_use]
    pub fn from_paths(paths: &LauncherPaths) -> Self {
        Self::new(paths.skin_preview_cache_dir())
    }

    /// 返回缓存目录路径。
    #[must_use]
    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// 返回指定皮肤对应的磁盘 `.webp` 快照文件路径。
    #[must_use]
    pub fn snapshot_path(&self, skin: &SavedSkin) -> PathBuf {
        let key = skin.preview_cache_key();
        self.cache_dir.join(format!("{key}.webp"))
    }

    /// 检查磁盘是否已存在有效的 `.webp` 缓存文件。
    #[must_use]
    pub fn get_cached(&self, skin: &SavedSkin) -> Option<PathBuf> {
        let path = self.snapshot_path(skin);
        if path.is_file() { Some(path) } else { None }
    }

    /// 确保目标皮肤的离线 3D WebP 缩略图已落盘并返回路径（无盔甲叠加）。
    pub fn ensure_preview(
        &self,
        store: &SkinStore,
        skin: &SavedSkin,
        config: &SnapshotConfig,
    ) -> Result<PathBuf> {
        self.ensure_preview_with_catalog(store, skin, None, config)
    }

    /// 确保目标皮肤的离线 3D WebP 缩略图已落盘并返回路径（支持按 `ArmorCatalog` 合成已保存的盔甲与纹饰）。
    ///
    /// 若命中磁盘缓存则直接返回；未命中则加载皮肤纹理、按需合成盔甲叠加层、执行 CPU 软光栅渲染与无损 WebP 编码，
    /// 并以原子写方式写入缓存目录。
    pub fn ensure_preview_with_catalog(
        &self,
        store: &SkinStore,
        skin: &SavedSkin,
        armor_catalog: Option<&ArmorCatalog>,
        config: &SnapshotConfig,
    ) -> Result<PathBuf> {
        if let Some(existing) = self.get_cached(skin) {
            return Ok(existing);
        }

        let texture = store.load_texture(skin)?;
        let composed_armor = skin
            .armor_loadout
            .as_ref()
            .filter(|l| !l.is_empty())
            .zip(armor_catalog)
            .map(|(loadout, catalog)| compose_loadout_textures(catalog, loadout));

        let overlay = composed_armor
            .as_ref()
            .zip(skin.armor_loadout.as_ref())
            .map(|(textures, loadout)| build_armor_overlay(textures, loadout));

        let webp_bytes = render_skin_snapshot_webp_with_armor(
            &texture,
            skin.variant.into(),
            None,
            overlay.as_ref(),
            config,
        )?;
        let target_path = self.snapshot_path(skin);
        write_bytes_atomic(&target_path, &webp_bytes)?;
        Ok(target_path)
    }

    /// 清理缓存目录中不再被当前皮肤列表引用的孤立或旧版本 `.webp` 文件，返回清理数量。
    pub fn cleanup_orphaned(&self, valid_skins: &[SavedSkin]) -> Result<usize> {
        if !self.cache_dir.is_dir() {
            return Ok(0);
        }

        let valid_names: HashSet<String> = valid_skins
            .iter()
            .map(|skin| format!("{}.webp", skin.preview_cache_key()))
            .collect();

        let entries = fs::read_dir(&self.cache_dir)
            .map_err(|source| CoreError::io(&self.cache_dir, source))?;

        let mut removed = 0_usize;
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if file_name.ends_with(".webp")
                && !valid_names.contains(file_name)
                && fs::remove_file(&path).is_ok()
            {
                removed = removed.saturating_add(1);
            }
        }

        Ok(removed)
    }
}

/// 根据持久化的四槽位盔甲穿搭方案，从本地缓存目录合成对应的 `ArmorTexture` 数组。
fn compose_loadout_textures(
    catalog: &ArmorCatalog,
    loadout: &SavedArmorLoadout,
) -> [Option<ArmorTexture>; 4] {
    std::array::from_fn(|idx| {
        let slot_kind = ArmorSlot::ALL[idx];
        compose_saved_slot_texture(catalog, slot_kind, &loadout.slots[idx])
    })
}

/// 组装离线快照渲染器使用的 `ArmorOverlay`。
fn build_armor_overlay<'a>(
    textures: &'a [Option<ArmorTexture>; 4],
    loadout: &SavedArmorLoadout,
) -> ArmorOverlay<'a> {
    let slot_render = |idx: usize| {
        textures[idx].as_ref().map(|texture| ArmorSlotRender {
            texture,
            enchanted: loadout.slots[idx].enchanted,
        })
    };
    ArmorOverlay {
        helmet: slot_render(0),
        chestplate: slot_render(1),
        leggings: slot_render(2),
        boots: slot_render(3),
        glint_phase: SNAPSHOT_ENCHANT_GLINT_PHASE,
    }
}

/// 合成单个已保存盔甲槽位的最终纹理（含皮革染色、叠加层与纹饰调色板重映射）。
fn compose_saved_slot_texture(
    catalog: &ArmorCatalog,
    slot_kind: ArmorSlot,
    slot: &SavedArmorSlot,
) -> Option<ArmorTexture> {
    let material_id = slot.material_id.as_deref()?;
    let material = catalog.materials.iter().find(|m| m.id == material_id)?;
    if material.helmet_only && slot_kind != ArmorSlot::Helmet {
        return None;
    }

    let is_leggings = slot_kind == ArmorSlot::Leggings;
    let base_path = if is_leggings {
        material.layer2_path.as_deref()?
    } else {
        material.layer1_path.as_deref()?
    };
    let base_png = read_cached_armor_png(catalog, base_path).ok()?;

    let overlay_png = if is_leggings {
        material.layer2_overlay_path.as_deref()
    } else {
        material.layer1_overlay_path.as_deref()
    }
    .and_then(|path| read_cached_armor_png(catalog, path).ok());

    let trim_pattern = slot
        .trim_pattern_id
        .as_deref()
        .and_then(|id| catalog.trim_patterns.iter().find(|p| p.id == id));
    let trim_material = slot
        .trim_material_id
        .as_deref()
        .and_then(|id| catalog.trim_materials.iter().find(|m| m.id == id));

    let trim_mask_png = trim_pattern
        .and_then(|pat| {
            if is_leggings {
                pat.layer2_mask_path.as_deref()
            } else {
                Some(pat.layer1_mask_path.as_path())
            }
        })
        .and_then(|path| read_cached_armor_png(catalog, path).ok());

    let (trim_base_palette_png, trim_material_palette_png) = if trim_mask_png.is_some() {
        let base_pal = catalog
            .trim_base_palette
            .as_deref()
            .and_then(|path| read_cached_armor_png(catalog, path).ok());
        let mat_pal = trim_material.and_then(|tm| {
            let pal_path = if tm.id == material.id {
                tm.darker_palette_path
                    .as_deref()
                    .unwrap_or(tm.palette_path.as_path())
            } else {
                tm.palette_path.as_path()
            };
            read_cached_armor_png(catalog, pal_path).ok()
        });
        (base_pal, mat_pal)
    } else {
        (None, None)
    };

    let base_tint = if material.dyeable {
        Some(slot.leather_color.unwrap_or(DEFAULT_LEATHER_COLOR))
    } else {
        None
    };

    compose_armor_texture(&ArmorComposeInput {
        base_png: &base_png,
        base_tint,
        overlay_png: overlay_png.as_deref(),
        trim_mask_png: trim_mask_png.as_deref(),
        trim_base_palette_png: trim_base_palette_png.as_deref(),
        trim_material_palette_png: trim_material_palette_png.as_deref(),
    })
    .ok()
}
