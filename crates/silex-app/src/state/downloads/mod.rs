//! 下载中心清单、Loader 选型缓存、任务队列与节流进度聚合状态实体。

pub(crate) mod actions;
pub(crate) mod loader;
pub(crate) mod loader_actions;
pub(crate) mod loader_exec;
pub(crate) mod task;

use std::collections::HashMap;

use gpui_kit::Context;
use silex_core::instance::LoaderKind;
use silex_core::minecraft::{VersionEntry, VersionManifest, VersionType};
use tokio_util::sync::CancellationToken;

pub(crate) use loader::{
    CONFIGURABLE_LOADERS, InstallTaskEvent, LoaderCompatNote, LoaderInstallSelection,
    LoaderListSlot, loader_display_name,
};
pub(crate) use task::{DownloadTaskItem, DownloadTaskStage, DownloadTaskStatus};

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

/// 下载中心状态实体。
pub(crate) struct DownloadStoreState {
    pub(crate) category: DownloadCategory,
    pub(crate) manifest: Option<VersionManifest>,
    pub(crate) manifest_loading: bool,
    #[allow(dead_code)]
    pub(crate) filter_tab: ManifestFilterTab,
    pub(crate) search_query: String,
    pub(crate) selected_version_id: Option<String>,
    pub(crate) loader_lists: HashMap<(String, &'static str), LoaderListSlot>,
    pub(crate) expanded_loader: Option<LoaderKind>,
    pub(crate) loader_selection: LoaderInstallSelection,
    pub(crate) tasks: Vec<DownloadTaskItem>,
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
            loader_lists: HashMap::new(),
            expanded_loader: None,
            loader_selection: LoaderInstallSelection::default(),
            tasks: Vec::new(),
            last_error: None,
        }
    }

    pub(crate) fn set_category(&mut self, category: DownloadCategory, cx: &mut Context<Self>) {
        if self.category != category {
            self.category = category;
            self.selected_version_id = None;
            self.expanded_loader = None;
            cx.notify();
        }
    }

    #[allow(dead_code)]
    pub(crate) fn set_filter_tab(&mut self, tab: ManifestFilterTab, cx: &mut Context<Self>) {
        if self.filter_tab != tab {
            self.filter_tab = tab;
            cx.notify();
        }
    }

    pub(crate) fn set_search(&mut self, query: impl Into<String>, cx: &mut Context<Self>) {
        let next = query.into();
        if self.search_query != next {
            self.search_query = next;
            cx.notify();
        }
    }

    /// 选中某个原版版本号进入安装确认视图，同时重置 Loader 折叠态与组合选择。
    pub(crate) fn select_version(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if self.selected_version_id != id {
            self.expanded_loader = None;
            self.loader_selection = LoaderInstallSelection::default();
        }
        self.selected_version_id = id;
        cx.notify();
    }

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

    pub(crate) fn active_running_task(&self) -> Option<&DownloadTaskItem> {
        self.tasks
            .iter()
            .find(|task| task.status == DownloadTaskStatus::Running)
    }

    #[allow(dead_code)]
    pub(crate) fn running_count(&self) -> usize {
        self.tasks
            .iter()
            .filter(|task| task.status == DownloadTaskStatus::Running)
            .count()
    }

    pub(crate) fn register_combined_task(
        &mut self,
        id: impl Into<String>,
        version: impl Into<String>,
        instance_name: impl Into<String>,
        loader_selection: LoaderInstallSelection,
        cx: &mut Context<Self>,
    ) -> CancellationToken {
        let token = CancellationToken::new();
        self.tasks.insert(
            0,
            DownloadTaskItem::new_combined(
                id,
                version,
                instance_name,
                loader_selection,
                token.clone(),
            ),
        );
        cx.notify();
        token
    }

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

    pub(crate) fn complete_task(&mut self, task_id: &str, cx: &mut Context<Self>) {
        if let Some(task) = self.tasks.iter_mut().find(|item| item.id == task_id) {
            task.status = DownloadTaskStatus::Completed;
            task.stage = DownloadTaskStage::Completed;
            task.stage_detail = None;
            task.speed_bytes_per_sec = 0;
            cx.notify();
        }
    }

    pub(crate) fn apply_task_events(
        &mut self,
        task_id: &str,
        events: &[InstallTaskEvent],
        cx: &mut Context<Self>,
    ) {
        if events.is_empty() {
            return;
        }
        if let Some(task) = self.tasks.iter_mut().find(|item| item.id == task_id) {
            for event in events {
                task.apply_task_event(event);
            }
            task.refresh_speed();
            cx.notify();
        }
    }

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

    pub(crate) fn clear_finished_tasks(&mut self, cx: &mut Context<Self>) {
        let before = self.tasks.len();
        self.tasks
            .retain(|task| task.status == DownloadTaskStatus::Running);
        if self.tasks.len() != before {
            cx.notify();
        }
    }
}
