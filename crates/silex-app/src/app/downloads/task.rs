//! 单个安装/下载任务的阶段枚举、进度聚合与测速状态。

use std::time::Instant;

use silex_core::minecraft::InstallEvent;
use silex_core::net::DownloadProgressEvent;
use tokio_util::sync::CancellationToken;

use crate::app::downloads::loader::{InstallTaskEvent, LoaderInstallSelection};

/// 单个下载任务的生命周期状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadTaskStatus {
    /// 正在执行。
    Running,
    /// 已全部完成并校验通过。
    Completed,
    /// 用户主动取消。
    Cancelled,
    /// 执行失败。
    Failed,
}

/// 单个下载任务当前所处的安装阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadTaskStage {
    /// 拉取版本总清单。
    FetchingManifest,
    /// 下载版本元数据。
    Metadata,
    /// 下载资源索引。
    AssetIndex,
    /// 并发下载核心文件与资源对象。
    DownloadingFiles,
    /// 安装 Mod Loader（Fabric / NeoForge / Forge / OptiFine）。
    InstallingLoader,
    /// 执行 Loader 后处理器（Java Processor）。
    RunningProcessor,
    /// 下载并硬链接安装社区资源或整合包。
    InstallingContent,
    /// 安装完成。
    Completed,
}

/// 单个安装/下载任务的聚合视图状态。
#[derive(Debug, Clone)]
pub struct DownloadTaskItem {
    /// 任务唯一标识。
    pub(crate) id: String,
    /// 目标版本号（如 `1.21.4`）。
    pub(crate) version: String,
    /// 目标实例显示名称（纯原版默认等同 `version`）。
    pub instance_name: String,
    /// 本次安装选用的 Mod Loader 组合（用于展示与重试）。
    pub(crate) loader_selection: LoaderInstallSelection,
    /// 当前安装阶段。
    pub stage: DownloadTaskStage,
    /// 可选次级阶段详情（如 `"Fabric 0.16.10"`）。
    pub stage_detail: Option<String>,
    /// 是否为社区资源/整合包下载任务（与原版 Loader 安装区分）。
    pub(crate) is_community: bool,
    /// 关联的 Modrinth 项目 ID（供列表页与详情页读取实时安装进度）。
    pub(crate) community_project_id: Option<String>,
    /// 关联的 Modrinth 版本 ID（供详情页版本行定位实时进度）。
    pub(crate) community_version_id: Option<String>,
    /// 已完成（含本地跳过）的文件数量。
    pub completed_files: usize,
    /// 计划总文件数量。
    pub total_files: usize,
    /// 已完成文件的累计字节数。
    pub downloaded_bytes: u64,
    /// 当前正在流式下载文件的已接收字节数（用于单文件与大文件平滑进度条）。
    pub(crate) in_flight_bytes: u64,
    /// 计划总字节数（非零时优先按字节比例计算平滑进度）。
    pub(crate) total_bytes: u64,
    /// 估算实时下载速率（字节/秒）。
    pub(crate) speed_bytes_per_sec: u64,
    /// 上次测速采样时的字节数。
    pub(crate) last_sample_bytes: u64,
    /// 上次测速采样时间。
    pub(crate) last_sample_at: Instant,
    /// 当前任务状态。
    pub status: DownloadTaskStatus,
    /// 失败时的错误摘要。
    pub(crate) error: Option<String>,
    /// 关联的取消令牌（点击取消即触发 `.part` 清理）。
    pub(crate) cancel_token: CancellationToken,
}

impl DownloadTaskItem {
    fn new_inner(
        id: String,
        version: String,
        instance_name: String,
        loader_selection: LoaderInstallSelection,
        cancel_token: CancellationToken,
    ) -> Self {
        Self {
            id,
            version,
            instance_name,
            loader_selection,
            stage: DownloadTaskStage::FetchingManifest,
            stage_detail: None,
            is_community: false,
            community_project_id: None,
            community_version_id: None,
            completed_files: 0,
            total_files: 0,
            downloaded_bytes: 0,
            in_flight_bytes: 0,
            total_bytes: 0,
            speed_bytes_per_sec: 0,
            last_sample_bytes: 0,
            last_sample_at: Instant::now(),
            status: DownloadTaskStatus::Running,
            error: None,
            cancel_token,
        }
    }

    /// 构造运行中的新下载任务。
    pub fn new_running(
        id: impl Into<String>,
        version: impl Into<String>,
        cancel_token: CancellationToken,
    ) -> Self {
        let ver = version.into();
        let instance_name = ver.clone();
        Self::new_inner(
            id.into(),
            ver,
            instance_name,
            LoaderInstallSelection::default(),
            cancel_token,
        )
    }

    /// 构造带实例名与 Loader 组合的联合安装任务。
    pub fn new_combined(
        id: impl Into<String>,
        version: impl Into<String>,
        instance_name: impl Into<String>,
        loader_selection: LoaderInstallSelection,
        cancel_token: CancellationToken,
    ) -> Self {
        Self::new_inner(
            id.into(),
            version.into(),
            instance_name.into(),
            loader_selection,
            cancel_token,
        )
    }

    /// 当前已接收总字节数（已完成文件 + 当前在途文件）。
    pub(crate) fn effective_downloaded_bytes(&self) -> u64 {
        self.downloaded_bytes.saturating_add(self.in_flight_bytes)
    }

    /// 计算 `[0.0, 1.0]` 范围内的归一化完成进度。
    pub fn progress_ratio(&self) -> f32 {
        match self.status {
            DownloadTaskStatus::Completed => 1.0,
            _ if self.total_bytes > 0 => (self.effective_downloaded_bytes() as f64
                / self.total_bytes as f64)
                .clamp(0.0, 1.0) as f32,
            _ if self.total_files == 0 => 0.0,
            _ => (self.completed_files as f32 / self.total_files as f32).clamp(0.0, 1.0),
        }
    }

    /// 剩余未完成文件数。
    pub fn remaining_files(&self) -> usize {
        self.total_files.saturating_sub(self.completed_files)
    }

    /// 将单条 [`InstallEvent`] 合流应用到任务聚合态。
    pub fn apply_event(&mut self, event: &InstallEvent) {
        match event {
            InstallEvent::FetchingManifest => {
                self.stage = DownloadTaskStage::FetchingManifest;
            }
            InstallEvent::DownloadingVersionMetadata { .. } => {
                self.stage = DownloadTaskStage::Metadata;
            }
            InstallEvent::DownloadingAssetIndex { .. } => {
                self.stage = DownloadTaskStage::AssetIndex;
            }
            InstallEvent::DownloadingFiles { total_files } => {
                self.stage = DownloadTaskStage::DownloadingFiles;
                self.total_files = *total_files;
            }
            InstallEvent::DownloadProgress(progress) => self.apply_download_progress(progress),
            InstallEvent::Completed {
                total_files,
                downloaded_files,
                skipped_files,
            } => {
                self.stage = DownloadTaskStage::Completed;
                self.total_files = *total_files;
                self.completed_files = downloaded_files.saturating_add(*skipped_files);
                self.speed_bytes_per_sec = 0;
                self.status = DownloadTaskStatus::Completed;
            }
        }
    }

    /// 将单条 [`InstallTaskEvent`] 合流应用到联合安装任务聚合态。
    pub fn apply_task_event(&mut self, event: &InstallTaskEvent) {
        match event {
            InstallTaskEvent::Vanilla(InstallEvent::Completed { .. }) => {
                // 原版阶段完成不立即将整个联合任务置为 Completed，等待后续 Loader 收尾。
                self.stage_detail = None;
            }
            InstallTaskEvent::Vanilla(inner) => self.apply_event(inner),
            InstallTaskEvent::Stage(stage, detail) => {
                self.stage = *stage;
                self.stage_detail = detail.clone();
            }
            InstallTaskEvent::FilesTotal(total) => {
                self.completed_files = 0;
                self.total_files = *total;
                self.downloaded_bytes = 0;
                self.in_flight_bytes = 0;
            }
            InstallTaskEvent::BytesTotal(total) => {
                self.total_bytes = *total;
            }
            InstallTaskEvent::InFlightBytes(bytes) => {
                self.in_flight_bytes = *bytes;
            }
            InstallTaskEvent::DownloadProgress(progress) => self.apply_download_progress(progress),
            InstallTaskEvent::Completed => {
                self.stage = DownloadTaskStage::Completed;
                self.stage_detail = None;
                self.in_flight_bytes = 0;
                self.speed_bytes_per_sec = 0;
                self.status = DownloadTaskStatus::Completed;
            }
        }
    }

    fn apply_download_progress(&mut self, progress: &DownloadProgressEvent) {
        match progress {
            DownloadProgressEvent::Skipped { bytes, .. }
            | DownloadProgressEvent::Completed { bytes, .. } => {
                self.completed_files = self.completed_files.saturating_add(1);
                self.downloaded_bytes = self.downloaded_bytes.saturating_add(*bytes);
                self.in_flight_bytes = 0;
            }
            DownloadProgressEvent::Progress {
                downloaded_bytes, ..
            } => {
                self.in_flight_bytes = *downloaded_bytes;
            }
            DownloadProgressEvent::Started { .. } | DownloadProgressEvent::Retrying { .. } => {}
        }
    }

    /// 刷新任务实时速率估算（按采样窗口平滑更新）。
    pub(crate) fn refresh_speed(&mut self) {
        let elapsed = self.last_sample_at.elapsed().as_secs_f64();
        if elapsed < 0.25 {
            return;
        }
        let current = self.effective_downloaded_bytes();
        let delta = current.saturating_sub(self.last_sample_bytes);
        self.speed_bytes_per_sec = (delta as f64 / elapsed) as u64;
        self.last_sample_bytes = current;
        self.last_sample_at = Instant::now();
    }
}
