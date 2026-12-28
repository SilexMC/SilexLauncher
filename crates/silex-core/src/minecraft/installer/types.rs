//! Minecraft 原版安装器的公共选项、阶段事件与统计报告类型。

use std::path::PathBuf;
use std::sync::Arc;

use crate::config::StorageLayout;
use crate::minecraft::manifest::VERSION_MANIFEST_V2_URL;
use crate::minecraft::rules::RuleContext;
use crate::net::DownloadProgressEvent;

/// 原版安装过程中的结构化阶段与进度事件（供 UI/CLI 自行本地化渲染）。
#[derive(Debug, Clone)]
pub enum InstallEvent {
    /// 正在拉取 `version_manifest_v2.json` 版本总清单。
    FetchingManifest,
    /// 正在下载或校验目标版本的 `<version>.json` 元数据。
    DownloadingVersionMetadata {
        /// 目标版本 ID。
        version_id: String,
    },
    /// 正在下载并解析资源索引文件 `assets/indexes/<id>.json`。
    DownloadingAssetIndex {
        /// 资源索引 ID。
        index_id: String,
    },
    /// 已汇总全部待下载文件，开始并发下载。
    DownloadingFiles {
        /// 本次安装纳入校验/下载的总文件数（含 `client.jar`、依赖库与资源对象）。
        total_files: usize,
    },
    /// 底层单文件下载进度事件透传。
    DownloadProgress(DownloadProgressEvent),
    /// 全部文件下载与校验完成。
    Completed {
        /// 纳入校验/下载的总文件数。
        total_files: usize,
        /// 实际经网络新下载的文件数。
        downloaded_files: usize,
        /// 命中本地完整校验而跳过的文件数。
        skipped_files: usize,
    },
}

/// 原版安装进度回调类型。
pub type InstallProgressCallback = Arc<dyn Fn(InstallEvent) + Send + Sync>;

/// 原版安装执行选项。
#[derive(Debug, Clone)]
pub struct InstallOptions {
    /// 共享资产写入根目录（方案 A 下为 `<silex_root>/shared/`；旧版兼容路径为 `.minecraft`）。
    pub minecraft_dir: PathBuf,
    /// 可选方案 A 存储布局；设置后会在 `shared/` 写入资产并可自动初始化独立实例。
    pub storage_layout: Option<StorageLayout>,
    /// 安装完成后是否在 `instances/<id>/` 自动初始化独立实例（仅在设置了 `storage_layout` 时生效）。
    pub auto_init_instance: bool,
    /// 自动初始化实例时的显示名称（为空时默认使用 `version_id`）。
    pub instance_name: Option<String>,
    /// 自动初始化实例时的自定义稳定 ID（为空时自动生成无冲突 slug）。
    pub instance_id: Option<String>,
    /// 用于筛选依赖库与 natives 的平台规则上下文。
    pub rule_context: RuleContext,
    /// `version_manifest_v2.json` 官方入口 URL（默认 Mojang 官方地址，测试可覆写）。
    pub manifest_url: String,
    /// 可选的本地版本总清单缓存路径。
    pub manifest_cache_path: Option<PathBuf>,
}

impl InstallOptions {
    /// 使用指定目录与当前运行平台构造默认安装选项（不自动初始化方案 A 实例）。
    pub fn new(minecraft_dir: impl Into<PathBuf>) -> Self {
        Self {
            minecraft_dir: minecraft_dir.into(),
            storage_layout: None,
            auto_init_instance: false,
            instance_name: None,
            instance_id: None,
            rule_context: RuleContext::current(),
            manifest_url: VERSION_MANIFEST_V2_URL.to_owned(),
            manifest_cache_path: None,
        }
    }

    /// 构造方案 A 安装选项：资产写入 `<silex_root>/shared/{assets,libraries,versions}`，
    /// 安装完成后默认在 `<silex_root>/instances/<id>/` 自动初始化独立实例。
    pub fn for_storage(layout: StorageLayout) -> Self {
        let shared_dir = layout.shared_dir();
        Self {
            minecraft_dir: shared_dir,
            storage_layout: Some(layout),
            auto_init_instance: true,
            instance_name: None,
            instance_id: None,
            rule_context: RuleContext::current(),
            manifest_url: VERSION_MANIFEST_V2_URL.to_owned(),
            manifest_cache_path: None,
        }
    }

    /// 设置方案 A 自动初始化实例的显示名称。
    pub fn with_instance_name(mut self, name: impl Into<String>) -> Self {
        self.instance_name = Some(name.into());
        self
    }

    /// 设置方案 A 自动初始化实例的自定义稳定 ID。
    pub fn with_instance_id(mut self, id: impl Into<String>) -> Self {
        self.instance_id = Some(id.into());
        self
    }

    /// 控制安装完成后是否自动在 `instances/` 初始化独立实例。
    pub fn with_auto_init_instance(mut self, enabled: bool) -> Self {
        self.auto_init_instance = enabled;
        self
    }

    /// 覆写平台规则上下文（用于交叉测试或指定目标平台）。
    pub fn with_rule_context(mut self, rule_context: RuleContext) -> Self {
        self.rule_context = rule_context;
        self
    }

    /// 覆写版本总清单官方地址（主要用于 `wiremock` 集成测试）。
    pub fn with_manifest_url(mut self, manifest_url: impl Into<String>) -> Self {
        self.manifest_url = manifest_url.into();
        self
    }

    /// 设置版本总清单的本地缓存文件路径。
    pub fn with_manifest_cache_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.manifest_cache_path = Some(path.into());
        self
    }
}

/// 原版安装完成后的结构化统计报告。
///
/// 类型参数 `I` 用于承载可选的实例关联记录：纯原版共享库安装返回 `InstallReport<()>`，
/// 经 `instance` 域编排并创建独立实例后返回 `InstallReport<InstanceRecord>`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallReport<I = ()> {
    /// 已安装的版本 ID。
    pub version_id: String,
    /// 本地 `<version>.json` 完整路径。
    pub version_json_path: PathBuf,
    /// 本地 `<version>.jar` 完整路径（若版本声明了 `downloads.client`）。
    pub client_jar_path: Option<PathBuf>,
    /// 本次安装校验/下载的核心文件总数（`client.jar` + 依赖库 + 资源对象）。
    pub total_files: usize,
    /// 实际新下载的文件数。
    pub downloaded_files: usize,
    /// 命中本地完整校验而跳过的文件数。
    pub skipped_files: usize,
    /// 本次新下载的累计字节数。
    pub downloaded_bytes: u64,
    /// 本次跳过文件的累计字节数。
    pub skipped_bytes: u64,
    /// 关联的资源索引 ID（若有）。
    pub asset_index_id: Option<String>,
    /// 资源索引是否标记为 `virtual`。
    pub is_virtual_assets: bool,
    /// 资源索引是否标记为 `map_to_resources`。
    pub map_to_resources: bool,
    /// 方案 A 安装模式下自动初始化的独立实例记录（若启用）。
    pub instance: Option<I>,
}

impl<I> InstallReport<I> {
    /// 将报告关联的实例记录映射为新类型。
    pub fn with_instance<T>(self, instance: Option<T>) -> InstallReport<T> {
        InstallReport {
            version_id: self.version_id,
            version_json_path: self.version_json_path,
            client_jar_path: self.client_jar_path,
            total_files: self.total_files,
            downloaded_files: self.downloaded_files,
            skipped_files: self.skipped_files,
            downloaded_bytes: self.downloaded_bytes,
            skipped_bytes: self.skipped_bytes,
            asset_index_id: self.asset_index_id,
            is_virtual_assets: self.is_virtual_assets,
            map_to_resources: self.map_to_resources,
            instance,
        }
    }
}
