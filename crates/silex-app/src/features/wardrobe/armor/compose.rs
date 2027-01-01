//! 3D 皮肤衣柜盔甲纹理异步 CPU 合成与内存缓存。

use std::path::Path;
use std::sync::Arc;

use gpui_kit::Context;
use silex_core::skin::{
    ArmorCatalog, ArmorMaterialEntry, ArmorTrimMaterialEntry, ArmorTrimPatternEntry,
    read_cached_armor_png,
};
use silex_skin::{
    ArmorComposeInput, ArmorSlot, ArmorTexture, DEFAULT_LEATHER_COLOR, compose_armor_texture,
};

use super::{ArmorSlotSelection, slot_index};
use crate::features::wardrobe::WardrobePage;
use crate::ui::skin_viewport::ViewportArmorSlot;

/// 合成盔甲纹理的内存缓存上限，避免长时间试穿后缓存无限增长。
const MAX_ARMOR_TEXTURE_CACHE_ENTRIES: usize = 64;

/// 单个未命中缓存槽位的后台合成任务描述符。
struct PendingArmorCompose {
    slot_idx: usize,
    is_leggings: bool,
    cache_key: String,
    selection: ArmorSlotSelection,
}

/// 单个槽位在后台线程完成合成后的回传条目。
struct ComposedSlotResult {
    slot_idx: usize,
    cache_key: String,
    texture: Option<Arc<ArmorTexture>>,
    enchanted: bool,
}

impl WardrobePage {
    /// 按当前 4 槽位配置合成（或复用缓存）盔甲纹理并下发至 3D 视口。
    ///
    /// - 当全部已装备槽位均命中内存缓存（或无任何装备）时，零磁盘 I/O 直接同步更新视口；
    /// - 存在任意未命中缓存的槽位时，将磁盘读取、PNG 解码与像素合成全部派发至后台线程，
    ///   并通过 `compose_epoch` 代际号防止乱序回写。
    pub(in crate::features::wardrobe) fn rebuild_armor_overlay(&mut self, cx: &mut Context<Self>) {
        self.armor.compose_epoch = self.armor.compose_epoch.wrapping_add(1);
        let epoch = self.armor.compose_epoch;
        self.armor.compose_task = None;

        let Some(catalog) = self.armor.catalog().cloned() else {
            self.viewport.update(cx, |vp, cx| {
                vp.set_armor_slots([None, None, None, None], cx)
            });
            return;
        };

        let mut composed_slots: [Option<ViewportArmorSlot>; 4] = [None, None, None, None];
        let mut pending = Vec::new();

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

            if let Some(cached) = self.armor.texture_cache.get(&cache_key) {
                composed_slots[idx] = Some(ViewportArmorSlot {
                    texture: Arc::clone(cached),
                    enchanted: selection.enchanted,
                });
            } else {
                pending.push(PendingArmorCompose {
                    slot_idx: idx,
                    is_leggings,
                    cache_key,
                    selection,
                });
            }
        }

        if pending.is_empty() {
            self.viewport
                .update(cx, |vp, cx| vp.set_armor_slots(composed_slots, cx));
            return;
        }

        let task = cx.spawn(async move |this, cx| {
            let results = cx
                .background_executor()
                .spawn(async move {
                    pending
                        .into_iter()
                        .map(|job| {
                            let texture = compose_pending_slot(&catalog, &job).map(Arc::new);
                            ComposedSlotResult {
                                slot_idx: job.slot_idx,
                                cache_key: job.cache_key,
                                texture,
                                enchanted: job.selection.enchanted,
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .await;

            drop(this.update(cx, |page, cx| {
                if page.armor.compose_epoch != epoch {
                    return;
                }
                page.armor.compose_task = None;

                for item in results {
                    if let Some(texture) = item.texture {
                        if page.armor.texture_cache.len() >= MAX_ARMOR_TEXTURE_CACHE_ENTRIES {
                            page.armor.texture_cache.clear();
                        }
                        page.armor
                            .texture_cache
                            .insert(item.cache_key, Arc::clone(&texture));
                        composed_slots[item.slot_idx] = Some(ViewportArmorSlot {
                            texture,
                            enchanted: item.enchanted,
                        });
                    }
                }

                page.viewport
                    .update(cx, |vp, cx| vp.set_armor_slots(composed_slots, cx));
            }));
        });

        self.armor.compose_task = Some(task);
    }
}

/// 在后台线程按槽位描述符查找目录条目并合成单件盔甲纹理。
fn compose_pending_slot(catalog: &ArmorCatalog, job: &PendingArmorCompose) -> Option<ArmorTexture> {
    let material_id = job.selection.material_id.as_deref()?;
    let mat = catalog.materials.iter().find(|m| m.id == material_id)?;
    let trim_pattern = job
        .selection
        .trim_pattern_id
        .as_deref()
        .and_then(|id| catalog.trim_patterns.iter().find(|p| p.id == id));
    let trim_material = job
        .selection
        .trim_material_id
        .as_deref()
        .and_then(|id| catalog.trim_materials.iter().find(|m| m.id == id));

    compose_slot_texture(
        catalog,
        job.is_leggings,
        mat,
        job.selection.leather_color,
        trim_pattern,
        trim_material,
    )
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

/// 安全读取可选缓存 PNG，失败时记录告警日志而非静默吞错。
fn read_optional_armor_png(
    catalog: &ArmorCatalog,
    path: &Path,
    material_id: &str,
    role: &'static str,
) -> Option<Vec<u8>> {
    match read_cached_armor_png(catalog, path) {
        Ok(bytes) => Some(bytes),
        Err(err) => {
            tracing::warn!(
                %err,
                material = %material_id,
                role,
                path = %path.display(),
                "读取盔甲可选缓存贴图失败"
            );
            None
        }
    }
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
    let overlay_png = overlay_path
        .and_then(|path| read_optional_armor_png(catalog, path, &material.id, "overlay"));

    let trim_mask_path = trim_pattern.and_then(|pat| {
        if is_leggings {
            pat.layer2_mask_path.as_deref()
        } else {
            Some(pat.layer1_mask_path.as_path())
        }
    });
    let trim_mask_png = trim_mask_path
        .and_then(|path| read_optional_armor_png(catalog, path, &material.id, "trim_mask"));

    let (trim_base_palette_png, trim_material_palette_png) = if trim_mask_png.is_some() {
        let base_pal = catalog.trim_base_palette.as_deref().and_then(|path| {
            read_optional_armor_png(catalog, path, &material.id, "trim_base_palette")
        });
        let mat_pal = trim_material.and_then(|tm| {
            // 同材质搭配时自动切换深色调色板，保持原版高对比度层次
            let pal_path = if tm.id == material.id {
                tm.darker_palette_path
                    .as_deref()
                    .unwrap_or(tm.palette_path.as_path())
            } else {
                tm.palette_path.as_path()
            };
            read_optional_armor_png(catalog, pal_path, &material.id, "trim_material_palette")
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
