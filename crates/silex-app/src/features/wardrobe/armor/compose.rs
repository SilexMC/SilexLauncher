//! 3D 皮肤衣柜盔甲纹理 CPU 合成与内存缓存。

use std::sync::Arc;

use gpui_kit::Context;
use silex_core::skin::{
    ArmorCatalog, ArmorMaterialEntry, ArmorTrimMaterialEntry, ArmorTrimPatternEntry,
    read_cached_armor_png,
};
use silex_skin::{
    ArmorComposeInput, ArmorSlot, ArmorTexture, DEFAULT_LEATHER_COLOR, compose_armor_texture,
};

use super::slot_index;
use crate::features::wardrobe::WardrobePage;
use crate::ui::skin_viewport::ViewportArmorSlot;

/// 合成盔甲纹理的内存缓存上限，避免长时间试穿后缓存无限增长。
const MAX_ARMOR_TEXTURE_CACHE_ENTRIES: usize = 64;

impl WardrobePage {
    /// 按当前 4 槽位配置合成（或复用缓存）盔甲纹理并同步下发至 3D 视口。
    pub(in crate::features::wardrobe) fn rebuild_armor_overlay(&mut self, cx: &mut Context<Self>) {
        let Some(catalog) = self.armor.catalog().cloned() else {
            self.viewport.update(cx, |vp, cx| {
                vp.set_armor_slots([None, None, None, None], cx)
            });
            return;
        };

        let mut composed_slots: [Option<ViewportArmorSlot>; 4] = [None, None, None, None];
        for slot_kind in ArmorSlot::ALL {
            let idx = slot_index(slot_kind);
            let selection = self.armor.slots[idx].clone();
            let Some(material_id) = selection.material_id.as_deref() else {
                continue;
            };
            let Some(mat) = catalog.materials.iter().find(|m| m.id == material_id) else {
                continue;
            };
            if mat.helmet_only && slot_kind != ArmorSlot::Helmet {
                continue;
            }

            let is_leggings = slot_kind == ArmorSlot::Leggings;
            let trim_pattern = selection
                .trim_pattern_id
                .as_deref()
                .and_then(|id| catalog.trim_patterns.iter().find(|p| p.id == id));
            let trim_material = selection
                .trim_material_id
                .as_deref()
                .and_then(|id| catalog.trim_materials.iter().find(|m| m.id == id));

            let cache_key = build_armor_cache_key(
                is_leggings,
                mat,
                selection.leather_color,
                trim_pattern,
                trim_material,
            );

            let texture = if let Some(cached) = self.armor.texture_cache.get(&cache_key) {
                Some(Arc::clone(cached))
            } else {
                compose_slot_texture(
                    &catalog,
                    is_leggings,
                    mat,
                    selection.leather_color,
                    trim_pattern,
                    trim_material,
                )
                .map(|tex| {
                    let arc = Arc::new(tex);
                    if self.armor.texture_cache.len() >= MAX_ARMOR_TEXTURE_CACHE_ENTRIES {
                        self.armor.texture_cache.clear();
                    }
                    self.armor.texture_cache.insert(cache_key, Arc::clone(&arc));
                    arc
                })
            };

            if let Some(texture) = texture {
                composed_slots[idx] = Some(ViewportArmorSlot {
                    texture,
                    enchanted: selection.enchanted,
                });
            }
        }

        self.viewport
            .update(cx, |vp, cx| vp.set_armor_slots(composed_slots, cx));
    }
}

/// 构造单个槽位合成纹理的稳定缓存键。
fn build_armor_cache_key(
    is_leggings: bool,
    material: &ArmorMaterialEntry,
    leather_color: Option<[u8; 3]>,
    trim_pattern: Option<&ArmorTrimPatternEntry>,
    trim_material: Option<&ArmorTrimMaterialEntry>,
) -> String {
    let layer = if is_leggings { "l2" } else { "l1" };
    let dye = match (material.dyeable, leather_color) {
        (true, Some([r, g, b])) => format!("{r:02x}{g:02x}{b:02x}"),
        _ => String::from("none"),
    };
    let pat = trim_pattern.map_or("none", |p| p.id.as_str());
    let trim_mat = trim_material.map_or("none", |m| m.id.as_str());
    format!("{layer}:{}:{dye}:{pat}:{trim_mat}", material.id)
}

/// 读取缓存 PNG 并调用 `silex_skin::compose_armor_texture` 合成单件盔甲纹理。
fn compose_slot_texture(
    catalog: &ArmorCatalog,
    is_leggings: bool,
    material: &ArmorMaterialEntry,
    leather_color: Option<[u8; 3]>,
    trim_pattern: Option<&ArmorTrimPatternEntry>,
    trim_material: Option<&ArmorTrimMaterialEntry>,
) -> Option<ArmorTexture> {
    let base_path = if is_leggings {
        material.layer2_path.as_deref()?
    } else {
        material.layer1_path.as_deref()?
    };
    let base_png = match read_cached_armor_png(catalog, base_path) {
        Ok(bytes) => bytes,
        Err(err) => {
            tracing::warn!(%err, material = %material.id, "读取盔甲底图缓存失败");
            return None;
        }
    };

    let overlay_path = if is_leggings {
        material.layer2_overlay_path.as_deref()
    } else {
        material.layer1_overlay_path.as_deref()
    };
    let overlay_png = overlay_path.and_then(|path| read_cached_armor_png(catalog, path).ok());

    let trim_mask_path = trim_pattern.and_then(|pat| {
        if is_leggings {
            pat.layer2_mask_path.as_deref()
        } else {
            Some(pat.layer1_mask_path.as_path())
        }
    });
    let trim_mask_png = trim_mask_path.and_then(|path| read_cached_armor_png(catalog, path).ok());

    let (trim_base_palette_png, trim_material_palette_png) = if trim_mask_png.is_some() {
        let base_pal = catalog
            .trim_base_palette
            .as_deref()
            .and_then(|path| read_cached_armor_png(catalog, path).ok());
        let mat_pal = trim_material.and_then(|tm| {
            // 同材质搭配时自动切换深色调色板，保持原版高对比度层次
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
        Some(leather_color.unwrap_or(DEFAULT_LEATHER_COLOR))
    } else {
        None
    };

    match compose_armor_texture(&ArmorComposeInput {
        base_png: &base_png,
        base_tint,
        overlay_png: overlay_png.as_deref(),
        trim_mask_png: trim_mask_png.as_deref(),
        trim_base_palette_png: trim_base_palette_png.as_deref(),
        trim_material_palette_png: trim_material_palette_png.as_deref(),
    }) {
        Ok(tex) => Some(tex),
        Err(err) => {
            tracing::warn!(%err, material = %material.id, "合成盔甲纹理失败");
            None
        }
    }
}
