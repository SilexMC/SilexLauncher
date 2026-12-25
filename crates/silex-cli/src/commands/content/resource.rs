//! `resource` 调试子命令：全局资源库自动纳管、启停、复用、实例秒复制、外部导入与 GC。

use std::path::PathBuf;

use clap::{Subcommand, ValueEnum};
use silex_content::store::{
    BlobSearchQuery, DuplicateInstanceRequest, ImportExternalRequest, ResourceKind, ResourceManager,
};
use silex_core::platform::config::{ConfigStore, LauncherPaths};

/// CLI 可选的资源类别参数。
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum CliResourceKind {
    /// 模组。
    Mod,
    /// 资源包。
    ResourcePack,
    /// 光影包。
    ShaderPack,
    /// 数据包。
    DataPack,
}

impl From<CliResourceKind> for ResourceKind {
    fn from(value: CliResourceKind) -> Self {
        match value {
            CliResourceKind::Mod => Self::Mod,
            CliResourceKind::ResourcePack => Self::ResourcePack,
            CliResourceKind::ShaderPack => Self::ShaderPack,
            CliResourceKind::DataPack => Self::DataPack,
        }
    }
}

/// `resource` 子命令支持的操作。
#[derive(Debug, Subcommand)]
pub(crate) enum ResourceAction {
    /// 扫描实例资源目录并执行 XMCL 式自动纳管与硬链接去重。
    Sync {
        /// 实例稳定 ID。
        instance_id: String,
        /// 可选覆写方案 A 存储根目录。
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// 列出指定实例已登记的资源。
    List {
        /// 实例稳定 ID。
        instance_id: String,
        /// 可选按资源类别过滤。
        #[arg(long, value_enum)]
        kind: Option<CliResourceKind>,
        /// 可选覆写方案 A 存储根目录。
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// 检索全局内容寻址资源库。
    Search {
        /// 可选关键词。
        #[arg(long)]
        keyword: Option<String>,
        /// 可选按类别过滤。
        #[arg(long, value_enum)]
        kind: Option<CliResourceKind>,
        /// 最大返回条数。
        #[arg(long)]
        limit: Option<usize>,
        /// 可选覆写方案 A 存储根目录。
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// 启用实例内指定资源（移除 `.disabled` 后缀）。
    Enable {
        /// 实例稳定 ID。
        instance_id: String,
        /// 实例内相对路径（如 `mods/sodium.jar.disabled`）。
        relative_path: String,
        /// 可选覆写方案 A 存储根目录。
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// 禁用实例内指定资源（追加 `.disabled` 后缀）。
    Disable {
        /// 实例稳定 ID。
        instance_id: String,
        /// 实例内相对路径（如 `mods/sodium.jar`）。
        relative_path: String,
        /// 可选覆写方案 A 存储根目录。
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// 从实例移除指定资源（解除硬链接并清理索引引用）。
    Remove {
        /// 实例稳定 ID。
        instance_id: String,
        /// 实例内相对路径。
        relative_path: String,
        /// 可选覆写方案 A 存储根目录。
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// 从全局资源库一键复用指定 SHA-256 到目标实例。
    Reuse {
        /// 实例稳定 ID。
        instance_id: String,
        /// 全局 blob 的 SHA-256。
        sha256: String,
        /// 挂载到实例子目录后的文件名。
        file_name: String,
        /// 资源类别。
        #[arg(long, value_enum)]
        kind: CliResourceKind,
        /// 可选覆写方案 A 存储根目录。
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// 基于硬链接快速复制已有独立实例。
    Duplicate {
        /// 源实例稳定 ID。
        source_id: String,
        /// 新实例显示名称。
        new_name: String,
        /// 可选指定新实例 ID。
        #[arg(long)]
        id: Option<String>,
        /// 一并复制 `saves/` 单人存档目录。
        #[arg(long)]
        include_saves: bool,
        /// 可选覆写方案 A 存储根目录。
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// 导入外部 `.minecraft` / PCL / HMCL 目录为方案 A 独立实例。
    Import {
        /// 外部源目录路径。
        source_dir: PathBuf,
        /// 新实例显示名称。
        name: String,
        /// 目标 Minecraft 版本号。
        #[arg(long = "mc")]
        mc_version: String,
        /// 可选指定新实例 ID。
        #[arg(long)]
        id: Option<String>,
        /// 跳过导入 `saves/` 存档目录。
        #[arg(long)]
        no_saves: bool,
        /// 可选覆写方案 A 存储根目录。
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// 执行孤儿 blob 垃圾回收（GC）。
    Gc {
        /// 可选覆写方案 A 存储根目录。
        #[arg(long)]
        root: Option<PathBuf>,
    },
}

/// 执行 `resource` 调试子命令。
pub(crate) fn run(action: ResourceAction) -> silex_content::Result<()> {
    match action {
        ResourceAction::Sync { instance_id, root } => {
            let mgr = resolve_manager(root)?;
            let r = mgr.sync_instance(&instance_id)?;
            println!(
                "同步完成 [{}]: 扫描 {} | 新纳管 {} | 去重 {} | 已链接 {} | 清理陈旧 {} | 降级复制 {}",
                instance_id,
                r.scanned_files,
                r.ingested_new,
                r.deduplicated,
                r.already_linked,
                r.removed_stale,
                r.copied_fallback
            );
        }
        ResourceAction::List {
            instance_id,
            kind,
            root,
        } => {
            let mgr = resolve_manager(root)?;
            let views = mgr.list_instance_resources(&instance_id, kind.map(Into::into))?;
            println!("实例 [{}] 已登记资源: {} 项", instance_id, views.len());
            for v in views {
                let state = if v.reference.enabled {
                    "启用"
                } else {
                    "禁用"
                };
                let name = v
                    .blob
                    .as_ref()
                    .map(|b| b.metadata.name.as_str())
                    .unwrap_or("-");
                println!(
                    "- [{}] {} | {} | {} | {} | {}",
                    state,
                    v.reference.relative_path,
                    v.reference.kind,
                    v.reference.link_mode,
                    name,
                    &v.reference.blob_sha256[..12.min(v.reference.blob_sha256.len())]
                );
            }
        }
        ResourceAction::Search {
            keyword,
            kind,
            limit,
            root,
        } => {
            let mgr = resolve_manager(root)?;
            let blobs = mgr.search_global_blobs(&BlobSearchQuery {
                kind: kind.map(Into::into),
                keyword,
                limit,
            })?;
            println!("全局资源库命中: {} 项", blobs.len());
            for b in blobs {
                println!(
                    "- {} | {} | {} | {}B | {}",
                    &b.hashes.sha256[..12.min(b.hashes.sha256.len())],
                    b.metadata.kind,
                    b.metadata.name,
                    b.hashes.size,
                    b.metadata.version.as_deref().unwrap_or("-")
                );
            }
        }
        ResourceAction::Enable {
            instance_id,
            relative_path,
            root,
        } => {
            let mgr = resolve_manager(root)?;
            let updated = mgr.set_resource_enabled(&instance_id, &relative_path, true)?;
            println!("已启用资源: [{}] {}", instance_id, updated.relative_path);
        }
        ResourceAction::Disable {
            instance_id,
            relative_path,
            root,
        } => {
            let mgr = resolve_manager(root)?;
            let updated = mgr.set_resource_enabled(&instance_id, &relative_path, false)?;
            println!("已禁用资源: [{}] {}", instance_id, updated.relative_path);
        }
        ResourceAction::Remove {
            instance_id,
            relative_path,
            root,
        } => {
            let mgr = resolve_manager(root)?;
            let removed = mgr.remove_resource(&instance_id, &relative_path)?;
            println!(
                "移除资源 [{}] {}: {}",
                instance_id,
                relative_path,
                if removed { "已移除" } else { "未找到" }
            );
        }
        ResourceAction::Reuse {
            instance_id,
            sha256,
            file_name,
            kind,
            root,
        } => {
            let mgr = resolve_manager(root)?;
            let entry = mgr.install_from_blob(&instance_id, &sha256, &file_name, kind.into())?;
            println!(
                "已复用至实例 [{}]: {} ({})",
                instance_id, entry.relative_path, entry.link_mode
            );
        }
        ResourceAction::Duplicate {
            source_id,
            new_name,
            id,
            include_saves,
            root,
        } => {
            let mgr = resolve_manager(root)?;
            let mut req = DuplicateInstanceRequest::new(new_name).with_saves(include_saves);
            if let Some(custom_id) = id {
                req = req.with_custom_id(custom_id);
            }
            let r = mgr.duplicate_instance(&source_id, req)?;
            println!(
                "已复制实例 [{}] -> [{}] {} | 硬链接资源 {} | 降级复制 {} | 独占文件 {}",
                source_id,
                r.instance.manifest.id,
                r.instance.manifest.name,
                r.linked_resources,
                r.copied_fallback_resources,
                r.copied_exclusive_files
            );
        }
        ResourceAction::Import {
            source_dir,
            name,
            mc_version,
            id,
            no_saves,
            root,
        } => {
            let mgr = resolve_manager(root)?;
            let mut req =
                ImportExternalRequest::new(source_dir, name, mc_version).with_saves(!no_saves);
            if let Some(custom_id) = id {
                req = req.with_custom_id(custom_id);
            }
            let r = mgr.import_external_instance(req)?;
            println!(
                "已导入外部目录 ({:?}) -> [{}] {} | 新纳管 {} | 去重 {} | 独占文件 {}",
                r.detected_layout,
                r.instance.manifest.id,
                r.instance.manifest.name,
                r.ingested_new,
                r.deduplicated,
                r.copied_exclusive_files
            );
        }
        ResourceAction::Gc { root } => {
            let mgr = resolve_manager(root)?;
            let r = mgr.collect_garbage()?;
            println!(
                "GC 完成: 扫描 {} | 清理 {} | 释放 {} 字节 | 跳过在用 {}",
                r.scanned_blobs, r.removed_blobs, r.freed_bytes, r.skipped_in_use
            );
        }
    }
    Ok(())
}

fn resolve_manager(root: Option<PathBuf>) -> silex_content::Result<ResourceManager> {
    if let Some(custom_root) = root {
        return ResourceManager::from_root(custom_root);
    }
    let paths = LauncherPaths::resolve()?;
    let config = ConfigStore::from_paths(&paths).load()?.config;
    ResourceManager::open(config.storage_layout())
}
