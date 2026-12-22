//! 下载中心清单、任务队列与节流进度聚合状态实体。

use gpui_kit::Context;
use silex_core::minecraft::{InstallEvent, VersionManifest};
use silex_core::net::DownloadProgressEvent;
use tokio_util::sync::CancellationToken;

/// 下载中心左侧窄栏分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(dead_code)]
pub(crate) enum DownloadCategory {
    /// Minecraft 原版客户端。
    #[default]
    Minecraft,
    /// 社区模组。
    Mods,
    /// 社区整合包。
    Modpacks,
    /// 数据包。
    Datapacks,
    /// 资源包。
    Resourcepacks,
    /// 光影包。
    Shaders,
    /// 下载任务队列详情。
    Tasks,
}

/// 单个下载任务的生命周期状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum DownloadTaskStatus {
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
#[allow(dead_code)]
pub(crate) enum DownloadTaskStage {
    /// 拉取版本总清单。
    FetchingManifest,
    /// 下载版本元数据。
    Metadata,
    /// 下载资源索引。
    AssetIndex,
    /// 并发下载核心文件与资源对象。
    DownloadingFiles,
    /// 安装完成。
    Completed,
}

/// 单个原版安装/下载任务的聚合视图状态。
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub(crate) struct DownloadTaskItem {
    /// 任务唯一标识。
    pub(crate) id: String,
    /// 目标版本号（如 `1.21.4`）。
    pub(crate) version: String,
    /// 当前安装阶段。
    pub(crate) stage: DownloadTaskStage,
    /// 已完成（含本地跳过）的文件数量。
    pub(crate) completed_files: usize,
    /// 计划总文件数量。
    pub(crate) total_files: usize,
    /// 累计已下载字节数。
    pub(crate) downloaded_bytes: u64,
    /// 当前任务状态。
    pub(crate) status: DownloadTaskStatus,
    /// 失败时的错误摘要。
    pub(crate) error: Option<String>,
    /// 关联的取消令牌（点击取消即触发 `.part` 清理）。
    pub(crate) cancel_token: CancellationToken,
}

#[allow(dead_code)]
impl DownloadTaskItem {
    /// 计算 `[0.0, 1.0]` 范围内的归一化完成进度。
    pub(crate) fn progress_ratio(&self) -> f32 {
        match self.status {
            DownloadTaskStatus::Completed => 1.0,
            _ if self.total_files == 0 => 0.0,
            _ => (self.completed_files as f32 / self.total_files as f32).clamp(0.0, 1.0),
        }
    }

    /// 剩余未完成文件数。
    pub(crate) fn remaining_files(&self) -> usize {
        self.total_files.saturating_sub(self.completed_files)
    }

    /// 将单条 [`InstallEvent`] 合流应用到任务聚合态。
    pub(crate) fn apply_event(&mut self, event: &InstallEvent) {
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
            InstallEvent::DownloadProgress(progress) => match progress {
                DownloadProgressEvent::Skipped { bytes, .. }
                | DownloadProgressEvent::Completed { bytes, .. } => {
                    self.completed_files = self.completed_files.saturating_add(1);
                    self.downloaded_bytes = self.downloaded_bytes.saturating_add(*bytes);
                }
                DownloadProgressEvent::Progress {
                    downloaded_bytes, ..
                } => {
                    self.downloaded_bytes = self.downloaded_bytes.max(*downloaded_bytes);
                }
                DownloadProgressEvent::Started { .. } | DownloadProgressEvent::Retrying { .. } => {}
            },
            InstallEvent::Completed {
                total_files,
                downloaded_files,
                skipped_files,
            } => {
                self.stage = DownloadTaskStage::Completed;
                self.total_files = *total_files;
                self.completed_files = downloaded_files.saturating_add(*skipped_files);
                self.status = DownloadTaskStatus::Completed;
            }
        }
    }
}

/// 下载中心状态实体。
#[allow(dead_code)]
pub(crate) struct DownloadStoreState {
    /// 当前选中的左侧分类。
    pub(crate) category: DownloadCategory,
    /// 已缓存的 Minecraft 官方版本总清单。
    pub(crate) manifest: Option<VersionManifest>,
    /// 是否正在拉取版本清单。
    pub(crate) manifest_loading: bool,
    /// 搜索框关键词。
    pub(crate) search_query: String,
    /// 全部下载任务列表（最新在前）。
    pub(crate) tasks: Vec<DownloadTaskItem>,
    /// 最近一次拉取或下载错误摘要。
    pub(crate) last_error: Option<String>,
}

#[allow(dead_code)]
impl DownloadStoreState {
    /// 构造默认下载中心状态。
    pub(crate) fn new() -> Self {
        Self {
            category: DownloadCategory::Minecraft,
            manifest: None,
            manifest_loading: false,
            search_query: String::new(),
            tasks: Vec::new(),
            last_error: None,
        }
    }

    /// 切换左侧下载分类。
    pub(crate) fn set_category(&mut self, category: DownloadCategory, cx: &mut Context<Self>) {
        if self.category != category {
            self.category = category;
            cx.notify();
        }
    }

    /// 返回首个正在运行中的下载任务（供主页灵动状态岛展示）。
    pub(crate) fn active_running_task(&self) -> Option<&DownloadTaskItem> {
        self.tasks
            .iter()
            .find(|task| task.status == DownloadTaskStatus::Running)
    }

    /// 注册一个新下载任务并返回其 [`CancellationToken`]。
    pub(crate) fn register_task(
        &mut self,
        id: impl Into<String>,
        version: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> CancellationToken {
        let token = CancellationToken::new();
        self.tasks.insert(
            0,
            DownloadTaskItem {
                id: id.into(),
                version: version.into(),
                stage: DownloadTaskStage::FetchingManifest,
                completed_files: 0,
                total_files: 0,
                downloaded_bytes: 0,
                status: DownloadTaskStatus::Running,
                error: None,
                cancel_token: token.clone(),
            },
        );
        cx.notify();
        token
    }

    /// 批量应用节流通道合流后的安装进度事件，仅触发一次 `cx.notify()`。
    pub(crate) fn apply_install_events(
        &mut self,
        task_id: &str,
        events: &[InstallEvent],
        cx: &mut Context<Self>,
    ) {
        if events.is_empty() {
            return;
        }
        if let Some(task) = self.tasks.iter_mut().find(|item| item.id == task_id) {
            for event in events {
                task.apply_event(event);
            }
            cx.notify();
        }
    }

    /// 取消指定下载任务（触发底层 `CancellationToken` 并清理 `.part`）。
    pub(crate) fn cancel_task(&mut self, task_id: &str, cx: &mut Context<Self>) {
        if let Some(task) = self.tasks.iter_mut().find(|item| item.id == task_id)
            && task.status == DownloadTaskStatus::Running
        {
            task.cancel_token.cancel();
            task.status = DownloadTaskStatus::Cancelled;
            cx.notify();
        }
    }

    /// 标记指定任务失败并记录诊断原因。
    pub(crate) fn fail_task(
        &mut self,
        task_id: &str,
        reason: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(task) = self.tasks.iter_mut().find(|item| item.id == task_id) {
            task.status = DownloadTaskStatus::Failed;
            task.error = Some(reason.into());
            cx.notify();
        }
    }
}
