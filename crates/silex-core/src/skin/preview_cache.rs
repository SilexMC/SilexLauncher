//! 离线 3D 静态皮肤快照的磁盘 WebP 缓存管理器。

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use silex_skin::{SNAPSHOT_RENDERER_VERSION, SnapshotConfig, render_skin_snapshot_webp};

use crate::config::LauncherPaths;
use crate::error::{CoreError, Result};
use crate::skin::model::{SavedSkin, SkinModelVariant};
use crate::skin::store::SkinStore;
use crate::sys::fs::write_bytes_atomic;

/// 基于皮肤内容哈希、模型变体与渲染器版本计算稳定的预览缓存键（32 位十六进制）。
#[must_use]
pub fn compute_preview_cache_key(skin_sha256: &str, variant: SkinModelVariant) -> String {
    let mut hasher = Sha256::new();
    hasher.update(skin_sha256.as_bytes());
    hasher.update(b":");
    hasher.update(variant.as_str().as_bytes());
    hasher.update(b":");
    hasher.update(SNAPSHOT_RENDERER_VERSION.as_bytes());
    let digest = hasher.finalize();
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(32);
    for &byte in &digest[..16] {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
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

    /// 确保目标皮肤的离线 3D WebP 缩略图已落盘并返回路径。
    ///
    /// 若命中磁盘缓存则直接返回；未命中则加载皮肤纹理、执行 CPU 软光栅渲染与无损 WebP 编码，
    /// 并以原子写方式写入缓存目录。
    pub fn ensure_preview(
        &self,
        store: &SkinStore,
        skin: &SavedSkin,
        config: &SnapshotConfig,
    ) -> Result<PathBuf> {
        if let Some(existing) = self.get_cached(skin) {
            return Ok(existing);
        }

        let texture = store.load_texture(skin)?;
        let webp_bytes = render_skin_snapshot_webp(&texture, skin.variant.into(), None, config)?;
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
