//! 共享只读与单例服务构造/打开辅助。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use silex_content::cache::{DEFAULT_MAX_CACHE_BYTES, ImageCache, RemoteCache};
use silex_core::auth::{AccountService, AccountStore};
use silex_core::config::{AppConfig, ConfigStore, LauncherPaths};
use silex_core::net::{DefaultMirrorProvider, MirrorProvider};
use tokio::sync::Mutex;

use crate::infra::i18n::AppLocale;
use crate::infra::network::{build_image_cache, build_shared_http_client};

/// 应用启动期解析出的目录布局、持久化配置与有效界面语言。
pub(crate) struct BootstrapConfig {
    /// 启动器标准跨平台目录布局。
    pub(crate) paths: Option<LauncherPaths>,
    /// 已加载或回退默认值的持久化配置。
    pub(crate) config: AppConfig,
    /// 合并配置覆盖后的有效界面语言。
    pub(crate) locale: AppLocale,
}

/// 全局共享的网络与缓存服务集合。
pub(crate) struct NetworkServices {
    /// 全局共享 HTTP 客户端（复用连接池、User-Agent、超时与代理策略）。
    pub(crate) http_client: reqwest::Client,
    /// 全局共享镜像源路由器（跨请求保留熔断冷却与 EMA 延迟感知健康状态）。
    pub(crate) mirror_provider: Arc<dyn MirrorProvider>,
    /// 全局远端图标缓存与 128x128 WebP 转码管理器。
    pub(crate) image_cache: Option<Arc<ImageCache>>,
}

/// 解析启动器目录布局并加载 `config.toml`（失败时安全回退默认配置）。
pub(crate) fn bootstrap_paths_and_config(initial_locale: AppLocale) -> BootstrapConfig {
    let paths = LauncherPaths::resolve().ok();
    if let Some(p) = paths.as_ref()
        && let Err(err) = p.ensure_base_dirs()
    {
        tracing::warn!(%err, "failed to pre-create launcher portable directories");
    }
    let config = paths
        .as_ref()
        .and_then(|p| {
            ConfigStore::new(p.config_file(), p.default_minecraft_dir())
                .load()
                .ok()
        })
        .map(|outcome| outcome.config)
        .unwrap_or_else(|| {
            let fallback_mc = paths
                .as_ref()
                .map(LauncherPaths::default_minecraft_dir)
                .unwrap_or_else(|| PathBuf::from(".minecraft"));
            AppConfig::with_default_minecraft_dir(fallback_mc)
        });
    let locale = config
        .locale
        .as_deref()
        .and_then(AppLocale::from_code)
        .unwrap_or(initial_locale);

    BootstrapConfig {
        paths,
        config,
        locale,
    }
}

/// 创建共享账号服务句柄（支持持久化 OS Keyring）。
pub(crate) fn build_account_service(
    paths: Option<&LauncherPaths>,
) -> Option<Arc<Mutex<AccountService>>> {
    paths.map(|p| {
        Arc::new(Mutex::new(AccountService::with_os_keyring(
            AccountStore::from_paths(p),
        )))
    })
}

/// 打开远端元数据与图片索引缓存（`remote_cache.db`）。
pub(crate) fn open_remote_cache(paths: Option<&LauncherPaths>) -> Option<Arc<RemoteCache>> {
    paths.and_then(|p| {
        match RemoteCache::open(
            p.remote_cache_db(),
            p.image_cache_dir(),
            DEFAULT_MAX_CACHE_BYTES,
        ) {
            Ok(cache) => Some(Arc::new(cache)),
            Err(err) => {
                tracing::warn!(
                    %err,
                    "failed to open remote_cache.db, running without persistent remote cache"
                );
                None
            }
        }
    })
}

/// 根据当前应用配置与可选的远端缓存构造共享网络与图片缓存服务。
pub(crate) fn build_network_services(
    config: &AppConfig,
    remote_cache: Option<&Arc<RemoteCache>>,
) -> NetworkServices {
    let http_client = build_shared_http_client(config);
    let mirror_provider: Arc<dyn MirrorProvider> =
        Arc::new(DefaultMirrorProvider::from_app_config(config));
    let image_cache = build_image_cache(remote_cache, &http_client, &mirror_provider);
    NetworkServices {
        http_client,
        mirror_provider,
        image_cache,
    }
}

/// 构建 Modrinth 项目详情在 `remote_cache.db` 中的标准元数据键。
pub fn project_cache_key(project_id: &str) -> String {
    format!("modrinth:project:{project_id}")
}

/// 在系统文件管理器中打开指定目录（若目录尚不存在则先自动创建，避免 Windows Explorer 回退到「文档」）。
pub(crate) fn open_folder(path: &Path) {
    if !path.exists()
        && let Err(err) = std::fs::create_dir_all(path)
    {
        tracing::warn!(%err, path = %path.display(), "failed to create directory before opening folder");
    }
    #[cfg(target_os = "windows")]
    let spawn_res = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let spawn_res = std::process::Command::new("open").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let spawn_res = std::process::Command::new("xdg-open").arg(path).spawn();

    if let Err(err) = spawn_res {
        tracing::warn!(%err, path = %path.display(), "failed to launch system file manager");
    }
}
