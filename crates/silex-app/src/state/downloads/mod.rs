//! 下载中心清单、任务队列与节流进度聚合状态实体。

pub(crate) mod actions;

use std::time::Instant;

use gpui_kit::Context;
use silex_core::minecraft::{InstallEvent, VersionEntry, VersionManifest, VersionType};
use silex_core::net::DownloadProgressEvent;
use tokio_util::sync::CancellationToken;

/// 下载中心左侧窄栏分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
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

/// Minecraft 原版清单分类标签。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(dead_code)]
pub(crate) enum ManifestFilterTab {
    /// 正式版（`release`）。
    #[default]
    Release,
    /// 预览/快照版（`snapshot`）。
    Snapshot,
    /// 远古版（`old_beta` / `old_alpha`）。
    Old,
}

/// 单个下载任务的生命周期状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
pub(crate) enum DownloadTaskStage {
    /// 拉取版本总清单。
    FetchingManifest,
    /// 下载版本元数据。
    Metadata,
    /// 下载资源索引。
    AssetIndex,
    /// 并发下载核心文件与资源对象。
    DownloadingFiles,
    /// 安装 Mod Loader（Fabric / NeoForge / Forge / OptiFine）。
    #[allow(dead_code)]
    InstallingLoader,
    /// 执行 Loader 后处理器（Java Processor）。
    #[allow(dead_code)]
    RunningProcessor,
    /// 下载并硬链接安装社区资源或整合包。
    #[allow(dead_code)]
    InstallingContent,
    /// 安装完成。
    Completed,
}

/// 单个原版安装/下载任务的聚合视图状态。
#[derive(Debug, Clone)]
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
    /// 估算实时下载速率（字节/秒）。
    pub(crate) speed_bytes_per_sec: u64,
    /// 上次测速采样时的字节数。
    pub(crate) last_sample_bytes: u64,
    /// 上次测速采样时间。
    pub(crate) last_sample_at: Instant,
    /// 当前任务状态。
    pub(crate) status: DownloadTaskStatus,
    /// 失败时的错误摘要。
    pub(crate) error: Option<String>,
    /// 关联的取消令牌（点击取消即触发 `.part` 清理）。
    pub(crate) cancel_token: CancellationToken,
}

impl DownloadTaskItem {
    /// 构造运行中的新下载任务。
    pub(crate) fn new_running(
        id: impl Into<String>,
        version: impl Into<String>,
        cancel_token: CancellationToken,
    ) -> Self {
        Self {
            id: id.into(),
            version: version.into(),
            stage: DownloadTaskStage::FetchingManifest,
            completed_files: 0,
            total_files: 0,
            downloaded_bytes: 0,
            speed_bytes_per_sec: 0,
            last_sample_bytes: 0,
            last_sample_at: Instant::now(),
            status: DownloadTaskStatus::Running,
            error: None,
            cancel_token,
        }
    }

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
                self.speed_bytes_per_sec = 0;
                self.status = DownloadTaskStatus::Completed;
            }
        }
    }

    /// 刷新任务实时速率估算（按采样窗口平滑更新）。
    pub(crate) fn refresh_speed(&mut self) {
        let elapsed = self.last_sample_at.elapsed().as_secs_f64();
        if elapsed < 0.25 {
            return;
        }
        let delta = self.downloaded_bytes.saturating_sub(self.last_sample_bytes);
        self.speed_bytes_per_sec = (delta as f64 / elapsed) as u64;
        self.last_sample_bytes = self.downloaded_bytes;
        self.last_sample_at = Instant::now();
    }
}

/// 下载中心状态实体。
pub(crate) struct DownloadStoreState {
    /// 当前选中的左侧分类。
    pub(crate) category: DownloadCategory,
    /// 已缓存的 Minecraft 官方版本总清单。
    pub(crate) manifest: Option<VersionManifest>,
    /// 是否正在拉取版本清单。
    pub(crate) manifest_loading: bool,
    /// 当前选中的原版清单分类标签。
    #[allow(dead_code)]
    pub(crate) filter_tab: ManifestFilterTab,
    /// 搜索框关键词。
    pub(crate) search_query: String,
    /// 当前点击进入安装配置页的版本 ID。
    pub(crate) selected_version_id: Option<String>,
    /// 全部下载任务列表（最新在前）。
    pub(crate) tasks: Vec<DownloadTaskItem>,
    /// 最近一次拉取或下载错误摘要。
    pub(crate) last_error: Option<String>,
}

impl DownloadStoreState {
    /// 构造默认下载中心状态。
    pub(crate) fn new() -> Self {
        Self {
            category: DownloadCategory::Minecraft,
            manifest: None,
            manifest_loading: false,
            filter_tab: ManifestFilterTab::Release,
            search_query: String::new(),
            selected_version_id: None,
            tasks: Vec::new(),
            last_error: None,
        }
    }

    /// 切换左侧下载分类。
    pub(crate) fn set_category(&mut self, category: DownloadCategory, cx: &mut Context<Self>) {
        if self.category != category {
            self.category = category;
            self.selected_version_id = None;
            cx.notify();
        }
    }

    /// 切换原版版本分类标签（正式版 / 预览版 / 远古版）。
    #[allow(dead_code)]
    pub(crate) fn set_filter_tab(&mut self, tab: ManifestFilterTab, cx: &mut Context<Self>) {
        if self.filter_tab != tab {
            self.filter_tab = tab;
            cx.notify();
        }
    }

    /// 更新版本号搜索关键词。
    pub(crate) fn set_search(&mut self, query: impl Into<String>, cx: &mut Context<Self>) {
        let next = query.into();
        if self.search_query != next {
            self.search_query = next;
            cx.notify();
        }
    }

    /// 选中某个原版版本号进入安装确认视图。
    pub(crate) fn select_version(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.selected_version_id = id;
        cx.notify();
    }

    /// 按当前标签与搜索词筛选版本清单条目（最多返回前 80 项保障渲染流畅）。
    #[allow(dead_code)]
    pub(crate) fn filtered_manifest_entries(&self) -> Vec<&VersionEntry> {
        let Some(manifest) = &self.manifest else {
            return Vec::new();
        };
        let kw = self.search_query.trim().to_ascii_lowercase();
        manifest
            .versions
            .iter()
            .filter(|entry| {
                let type_ok = if !kw.is_empty() {
                    true
                } else {
                    match self.filter_tab {
                        ManifestFilterTab::Release => entry.version_type == VersionType::Release,
                        ManifestFilterTab::Snapshot => entry.version_type == VersionType::Snapshot,
                        ManifestFilterTab::Old => matches!(
                            entry.version_type,
                            VersionType::OldBeta | VersionType::OldAlpha
                        ),
                    }
                };
                type_ok && (kw.is_empty() || entry.id.to_ascii_lowercase().contains(&kw))
            })
            .take(80)
            .collect()
    }

    /// 返回首个正在运行中的下载任务（供主页灵动状态岛展示）。
    pub(crate) fn active_running_task(&self) -> Option<&DownloadTaskItem> {
        self.tasks
            .iter()
            .find(|task| task.status == DownloadTaskStatus::Running)
    }

    /// 统计当前运行中的下载任务数量。
    #[allow(dead_code)]
    pub(crate) fn running_count(&self) -> usize {
        self.tasks
            .iter()
            .filter(|task| task.status == DownloadTaskStatus::Running)
            .count()
    }

    /// 注册一个新下载任务并返回其 [`CancellationToken`]。
    pub(crate) fn register_task(
        &mut self,
        id: impl Into<String>,
        version: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> CancellationToken {
        let token = CancellationToken::new();
        self.tasks
            .insert(0, DownloadTaskItem::new_running(id, version, token.clone()));
        cx.notify();
        token
    }

    /// 注册一个内容/整合包安装任务并返回其 [`CancellationToken`]。
    #[allow(dead_code)]
    pub(crate) fn register_content_task(
        &mut self,
        id: impl Into<String>,
        label: impl Into<String>,
        stage: DownloadTaskStage,
        cx: &mut Context<Self>,
    ) -> CancellationToken {
        let token = CancellationToken::new();
        let mut item = DownloadTaskItem::new_running(id, label, token.clone());
        item.stage = stage;
        self.tasks.insert(0, item);
        cx.notify();
        token
    }

    /// 标记指定任务成功完成。
    #[allow(dead_code)]
    pub(crate) fn complete_task(&mut self, task_id: &str, cx: &mut Context<Self>) {
        if let Some(task) = self.tasks.iter_mut().find(|item| item.id == task_id) {
            task.status = DownloadTaskStatus::Completed;
            task.stage = DownloadTaskStage::Completed;
            task.speed_bytes_per_sec = 0;
            cx.notify();
        }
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
            task.refresh_speed();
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
            task.speed_bytes_per_sec = 0;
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
            task.speed_bytes_per_sec = 0;
            task.error = Some(reason.into());
            cx.notify();
        }
    }

    /// 清理所有已结束（已完成 / 已取消 / 已失败）的历史任务条目。
    pub(crate) fn clear_finished_tasks(&mut self, cx: &mut Context<Self>) {
        let before = self.tasks.len();
        self.tasks
            .retain(|task| task.status == DownloadTaskStatus::Running);
        if self.tasks.len() != before {
            cx.notify();
        }
    }
}
