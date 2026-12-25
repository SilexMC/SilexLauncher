//! `instance` 调试子命令：方案 A 独立实例的列表、创建、改名与删除。

use std::path::PathBuf;

use clap::{Subcommand, ValueEnum};
use silex_core::CoreError;
use silex_core::instance::{
    CreateInstanceRequest, InstanceManager, LoaderKind, LoaderSpec, scan_instance_worlds,
};
use silex_core::platform::config::{ConfigStore, LauncherPaths};

/// CLI 可选的 Mod Loader 类型参数。
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum CliLoaderKind {
    /// 原版 Minecraft。
    Vanilla,
    /// Fabric Loader。
    Fabric,
    /// NeoForge Loader。
    Neoforge,
    /// Minecraft Forge。
    Forge,
    /// OptiFine。
    Optifine,
}

impl From<CliLoaderKind> for LoaderKind {
    fn from(value: CliLoaderKind) -> Self {
        match value {
            CliLoaderKind::Vanilla => Self::Vanilla,
            CliLoaderKind::Fabric => Self::Fabric,
            CliLoaderKind::Neoforge => Self::NeoForge,
            CliLoaderKind::Forge => Self::Forge,
            CliLoaderKind::Optifine => Self::OptiFine,
        }
    }
}

/// `instance` 子命令支持的操作。
#[derive(Debug, Subcommand)]
pub(crate) enum InstanceAction {
    /// 列出全部独立实例（按最后游玩时间降序）。
    List {
        /// 可选覆写方案 A 存储根目录。
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// 创建一个新的独立实例。
    Create {
        /// 实例显示名称。
        name: String,
        /// 目标 Minecraft 原版版本号（如 `1.21.4`）。
        #[arg(long = "mc")]
        mc_version: String,
        /// 可选 Mod Loader 类型（默认原版）。
        #[arg(long, value_enum, default_value_t = CliLoaderKind::Vanilla)]
        loader: CliLoaderKind,
        /// 当 `--loader` 非原版时指定 Loader 版本号。
        #[arg(long)]
        loader_version: Option<String>,
        /// 可选显式指定稳定目录 ID。
        #[arg(long)]
        id: Option<String>,
        /// 可选覆写方案 A 存储根目录。
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// 修改实例显示名称（不动目录与稳定 ID）。
    Rename {
        /// 实例稳定 ID。
        id: String,
        /// 新的显示名称。
        new_name: String,
        /// 可选覆写方案 A 存储根目录。
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// 删除指定稳定 ID 的独立实例目录。
    Remove {
        /// 实例稳定 ID。
        id: String,
        /// 可选覆写方案 A 存储根目录。
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// 扫描并列出指定实例的单人世界存档（读取 `level.dat` NBT 摘要）。
    Worlds {
        /// 实例稳定 ID。
        id: String,
        /// 可选覆写方案 A 存储根目录。
        #[arg(long)]
        root: Option<PathBuf>,
    },
}

/// 执行 `instance` 子命令。
pub(crate) fn run(action: InstanceAction) -> silex_core::Result<()> {
    match action {
        InstanceAction::List { root } => run_list(root),
        InstanceAction::Create {
            name,
            mc_version,
            loader,
            loader_version,
            id,
            root,
        } => run_create(name, mc_version, loader, loader_version, id, root),
        InstanceAction::Rename { id, new_name, root } => run_rename(&id, &new_name, root),
        InstanceAction::Remove { id, root } => run_remove(&id, root),
        InstanceAction::Worlds { id, root } => run_worlds(&id, root),
    }
}

fn resolve_manager(root: Option<PathBuf>) -> silex_core::Result<InstanceManager> {
    if let Some(custom_root) = root {
        return Ok(InstanceManager::from_root(custom_root));
    }
    let paths = LauncherPaths::resolve()?;
    let config = ConfigStore::from_paths(&paths).load()?.config;
    Ok(InstanceManager::new(config.storage_layout()))
}

fn run_list(root: Option<PathBuf>) -> silex_core::Result<()> {
    let manager = resolve_manager(root)?;
    let report = manager.list()?;

    println!(
        "独立实例目录: {}（共 {} 个实例，跳过 {} 个）",
        manager.layout().instances_dir().display(),
        report.instances.len(),
        report.skipped.len()
    );
    for rec in &report.instances {
        let m = &rec.manifest;
        let loader_desc = match m.loader.kind {
            LoaderKind::Vanilla => "vanilla".to_owned(),
            other => format!("{:?} {}", other, m.loader.version.as_deref().unwrap_or("-")),
        };
        println!(
            "- [{}] {} | MC {} | {} | 游玩 {}s",
            m.id, m.name, m.mc_version, loader_desc, m.play_time_secs
        );
    }
    for skip in &report.skipped {
        println!("! 跳过目录 {}: {}", skip.dir_name, skip.reason);
    }
    Ok(())
}

fn run_create(
    name: String,
    mc_version: String,
    loader: CliLoaderKind,
    loader_version: Option<String>,
    id: Option<String>,
    root: Option<PathBuf>,
) -> silex_core::Result<()> {
    let manager = resolve_manager(root)?;
    let loader_kind: LoaderKind = loader.into();
    let loader_spec = if loader_kind == LoaderKind::Vanilla {
        LoaderSpec::vanilla()
    } else {
        let ver = loader_version.ok_or_else(|| CoreError::InvalidConfig {
            detail: format!("--loader-version is required for loader {loader_kind:?}"),
        })?;
        LoaderSpec::new(loader_kind, ver)
    };

    let mut req = CreateInstanceRequest::new(name, mc_version).with_loader(loader_spec);
    if let Some(custom_id) = id {
        req = req.with_custom_id(custom_id);
    }
    let rec = manager.create(req)?;
    println!(
        "已创建独立实例: [{}] {} -> {}",
        rec.manifest.id,
        rec.manifest.name,
        rec.instance_dir.display()
    );
    Ok(())
}

fn run_rename(id: &str, new_name: &str, root: Option<PathBuf>) -> silex_core::Result<()> {
    let manager = resolve_manager(root)?;
    let rec = manager.rename(id, new_name)?;
    println!(
        "已重命名实例 [{}]: {}（目录未变更: {}）",
        rec.manifest.id,
        rec.manifest.name,
        rec.instance_dir.display()
    );
    Ok(())
}

fn run_remove(id: &str, root: Option<PathBuf>) -> silex_core::Result<()> {
    let manager = resolve_manager(root)?;
    manager.remove(id)?;
    println!("已删除独立实例: [{id}]");
    Ok(())
}

fn run_worlds(id: &str, root: Option<PathBuf>) -> silex_core::Result<()> {
    let manager = resolve_manager(root)?;
    let record = manager.get(id)?;
    let report = scan_instance_worlds(&record)?;
    println!(
        "实例 [{id}] 存档目录: {}（共 {} 个存档，跳过 {} 个）",
        record.saves_dir().display(),
        report.worlds.len(),
        report.skipped.len()
    );
    for w in &report.worlds {
        let ver = w.version_name.as_deref().unwrap_or("-");
        let icon_flag = if w.icon_path.is_some() {
            "含图标"
        } else {
            "无图标"
        };
        println!(
            "- [{}] {} | {:?}{} | 版本 {} | {}",
            w.folder_name,
            w.level_name,
            w.game_mode,
            if w.hardcore { " (极限)" } else { "" },
            ver,
            icon_flag
        );
    }
    for skip in &report.skipped {
        println!("! 跳过存档 {}: {}", skip.folder_name, skip.reason);
    }
    Ok(())
}
