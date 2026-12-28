//! `info` 子命令：输出环境路径、默认配置、镜像路由与离线认证自检信息。

use silex_core::auth::mc_authkit::offline;
use silex_core::config::{ConfigLoadStatus, ConfigStore, LauncherPaths};
use silex_core::net::mirror::{DefaultMirrorProvider, MirrorProvider, ResourceKind};

/// SilexLauncher 官方默认公开 Azure App Client ID（OAuth 2.0 Public Client，非机密）。
const DEFAULT_MICROSOFT_CLIENT_ID: &str = "c7ed5fd1-6fc9-4702-a507-748d25bb1e8b";

/// 按“运行期环境变量 -> 编译期环境变量 -> 官方默认公开 ID”顺序解析微软 Client ID。
fn resolve_microsoft_client_id() -> String {
    if let Ok(runtime_id) = std::env::var("SILEX_MS_CLIENT_ID")
        && !runtime_id.trim().is_empty()
    {
        return runtime_id;
    }
    if let Some(compile_id) = option_env!("SILEX_MS_CLIENT_ID")
        && !compile_id.trim().is_empty()
    {
        return compile_id.to_owned();
    }
    DEFAULT_MICROSOFT_CLIENT_ID.to_owned()
}

/// 执行 `info` 诊断输出。
pub(crate) fn run() -> silex_core::Result<()> {
    let paths = LauncherPaths::resolve()?;
    let store = ConfigStore::from_paths(&paths);
    let outcome = store.load()?;
    let config = outcome.config;
    let mirror = DefaultMirrorProvider::new(config.mirror.clone());
    let candidates = mirror.resolve_candidates(
        ResourceKind::VersionMetadata,
        "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json",
    )?;
    let offline_smoke = offline::authenticate("Steve")?;

    println!("SilexLauncher Core CLI v{}", env!("CARGO_PKG_VERSION"));
    println!("配置目录: {}", paths.config_dir.display());
    println!("配置文件路径: {}", store.config_path().display());
    match &outcome.status {
        ConfigLoadStatus::Loaded => println!("配置加载状态: 已从现有配置加载"),
        ConfigLoadStatus::CreatedDefault => {
            println!("配置加载状态: 配置文件不存在，使用默认配置")
        }
        ConfigLoadStatus::RecoveredFromCorruption {
            backup_path,
            reason,
        } => {
            println!(
                "配置加载状态: 配置文件已损坏，已备份至 {} 并回退默认配置（原因: {}）",
                backup_path.display(),
                reason
            );
        }
    }
    let layout = config.storage_layout();
    println!("数据目录: {}", paths.data_dir.display());
    println!("方案 A 存储根目录: {}", layout.root().display());
    println!("共享资产目录: {}", layout.shared_dir().display());
    println!("全局资源库目录: {}", layout.resources_dir().display());
    println!("独立实例仓目录: {}", layout.instances_dir().display());
    println!("微软公开 Client ID: {}", resolve_microsoft_client_id());
    println!("版本清单候选源: {}", candidates.join(" -> "));
    println!(
        "mc-authkit 离线自检: {} ({})",
        offline_smoke.username, offline_smoke.uuid
    );
    Ok(())
}
