//! Minecraft 原版安装器的公共选项、阶段事件与统计报告类型。

use std::path::PathBuf;
use std::sync::Arc;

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
    /// 目标 `.minecraft` 根目录。
    pub minecraft_dir: PathBuf,
    /// 用于筛选依赖库与 natives 的平台规则上下文。
    pub rule_context: RuleContext,
    /// `version_manifest_v2.json` 官方入口 URL（默认 Mojang 官方地址，测试可覆写）。
    pub manifest_url: String,
    /// 可选的本地版本总清单缓存路径。
    pub manifest_cache_path: Option<PathBuf>,
}

impl InstallOptions {
    /// 使用指定 `.minecraft` 根目录与当前运行平台构造默认安装选项。
    pub fn new(minecraft_dir: impl Into<PathBuf>) -> Self {
        Self {
            minecraft_dir: minecraft_dir.into(),
            rule_context: RuleContext::current(),
            manifest_url: VERSION_MANIFEST_V2_URL.to_owned(),
            manifest_cache_path: None,
        }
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallReport {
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
}
