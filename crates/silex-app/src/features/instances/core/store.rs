//! 独立实例列表、Java 探测缓存与启动阶段状态实体（方案 A）。

use gpui_kit::{AsyncApp, Context, Task, WeakEntity};
use rust_i18n::t;
use silex_content::modpack::MrpackExportReport;
use silex_core::config::StorageLayout;
use silex_core::instance::{InstanceManager, InstanceRecord, LoaderKind, LoaderSpec};
use silex_core::java::{JavaInstallation, detect_all_javas, inspect_java_executable};
use tokio_util::sync::CancellationToken;

use crate::infra::runtime::TokioRuntime;

/// 实例库排序方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum InstanceSort {
    /// 按最后游玩时间降序（默认，与 `InstanceManager::list` 排序一致）。
    #[default]
    LastPlayed,
    /// 按实例显示名称字母序排序。
    Name,
}

/// 实例详情页四个子标签。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum InstanceDetailTab {
    /// 内容（模组 / 资源包 / 光影）。
    #[default]
    Content,
    /// 单人世界存档。
    Worlds,
    /// 单版本独立设置。
    Settings,
    /// 整合包导出。
    Export,
}

/// 主页一键启动当前所处阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum LaunchPhase {
    /// 空闲待命。
    #[default]
    Idle,
    /// 正在校验或续期账号凭据。
    Auth,
    /// 正在检查并匹配 Java 运行时。
    Java,
    /// 正在解压 natives 与补齐启动参数。
    Natives,
    /// 游戏进程正在运行。
    Running,
}

/// 返回加载器类型简短名称（原版返回 `None`，不含版本号）。
pub(crate) fn loader_kind_label(kind: LoaderKind) -> Option<&'static str> {
    match kind {
        LoaderKind::Vanilla => None,
        LoaderKind::Fabric => Some("Fabric"),
        LoaderKind::NeoForge => Some("NeoForge"),
        LoaderKind::Forge => Some("Forge"),
        LoaderKind::OptiFine => Some("OptiFine"),
    }
}

/// 将 [`LoaderSpec`] 格式化为简短徽标文案（原版返回 `None`）。
pub fn loader_badge_label(spec: &LoaderSpec) -> Option<String> {
    let prefix = loader_kind_label(spec.kind)?;
    match spec
        .version
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        Some(ver) => Some(format!("{prefix} {ver}")),
        None => Some(prefix.to_owned()),
    }
}

/// 将累计游玩秒数格式化为简短可读时长（`0` 秒返回空字符串）。
pub fn format_play_time_minutes(secs: u64) -> String {
    if secs == 0 {
        return String::new();
    }
    if secs < 60 {
        return "<1m".to_owned();
    }
    let total_mins = secs / 60;
    let hours = total_mins / 60;
    let mins = total_mins % 60;
    if hours > 0 {
        format!("{hours}h {mins}m")
    } else {
        format!("{mins}m")
    }
}

/// 将累计游玩秒数格式化为带本地化标签的展示文本（`0` 秒返回 `None`）。
pub(crate) fn format_play_time_localized(secs: u64) -> Option<String> {
    if secs == 0 {
        return None;
    }
    if secs < 60 {
        return Some(t!("versions.play_time_less_than_min").to_string());
    }
    let total_mins = secs / 60;
    let hours = total_mins / 60;
    let mins = total_mins % 60;
    if hours > 0 {
        Some(t!("versions.play_time_hours", hours = hours, mins = mins).to_string())
    } else {
        Some(t!("versions.play_time_minutes", mins = mins).to_string())
    }
}

/// 独立实例与启动状态实体。
pub(crate) struct InstanceStoreState {
    /// 已扫描到的独立实例列表（方案 A）。
    pub(crate) instances: Vec<InstanceRecord>,
    /// 主页当前选中的活跃实例稳定 ID。
    pub(crate) active_instance_id: Option<String>,
    /// 实例页当前进入详情的实例稳定 ID（`None` 时展示磁贴网格）。
    pub(crate) editing_instance_id: Option<String>,
    /// 实例详情页当前激活标签。
    pub(crate) detail_tab: InstanceDetailTab,
    /// 实例列表搜索关键词。
    pub(crate) search_query: String,
    /// 实例列表排序方式。
    pub(crate) sort: InstanceSort,
    /// 待二次确认删除的实例稳定 ID。
    pub(crate) confirm_delete_id: Option<String>,
    /// 当前启动阶段。
    pub(crate) launch_phase: LaunchPhase,
    /// 当前启动准备进度（0.0–1.0）。
    pub(crate) launch_progress: f32,
    /// 自动探测到的本机 Java 运行时列表。
    pub(crate) javas: Vec<JavaInstallation>,
    /// 是否正在扫描实例或探测 Java。
    pub(crate) loading: bool,
    /// 是否正在导入外部 `.minecraft` / PCL / HMCL 目录。
    pub(crate) importing_external: bool,
    /// 是否正在导出 `.mrpack` 整合包。
    pub(crate) exporting: bool,
    /// 当前正在执行硬链接复制的源实例稳定 ID（用于防重入与加载态展示）。
    pub(crate) duplicating_instance_id: Option<String>,
    /// 当前正在执行删除的实例稳定 ID（用于防重入与删除中禁用态展示）。
    pub(crate) deleting_instance_id: Option<String>,
    /// 最近一次 `.mrpack` 导出报告。
    pub(crate) last_export_report: Option<MrpackExportReport>,
    /// 最近一次扫描或启动错误信息。
    pub(crate) last_error: Option<String>,
    /// 当前启动准备流程的取消令牌。
    pub(crate) launch_cancel: Option<CancellationToken>,
    _scan_task: Option<Task<()>>,
    _java_task: Option<Task<()>>,
    _launch_task: Option<Task<()>>,
}

impl InstanceStoreState {
    /// 构造默认实例状态。
    pub(crate) fn new() -> Self {
        Self {
            instances: Vec::new(),
            active_instance_id: None,
            editing_instance_id: None,
            detail_tab: InstanceDetailTab::Content,
            search_query: String::new(),
            sort: InstanceSort::LastPlayed,
            confirm_delete_id: None,
            launch_phase: LaunchPhase::Idle,
            launch_progress: 0.0,
            javas: Vec::new(),
            loading: false,
            importing_external: false,
            exporting: false,
            duplicating_instance_id: None,
            deleting_instance_id: None,
            last_export_report: None,
            last_error: None,
            launch_cancel: None,
            _scan_task: None,
            _java_task: None,
            _launch_task: None,
        }
    }

    /// 返回当前是否正在执行实例硬链接复制任务。
    pub(crate) fn is_duplicating(&self) -> bool {
        self.duplicating_instance_id.is_some()
    }

    /// 返回当前是否正在执行实例删除任务。
    pub(crate) fn is_deleting(&self) -> bool {
        self.deleting_instance_id.is_some()
    }

    /// 返回当前是否存在正在进行中的实例变更（复制或删除），用于两类操作互斥防重入。
    pub(crate) fn is_mutating_instance(&self) -> bool {
        self.is_duplicating() || self.is_deleting()
    }

    /// 返回当前活跃实例（未显式选中时回落至首项）。
    pub(crate) fn active_instance(&self) -> Option<&InstanceRecord> {
        if let Some(active_id) = self.active_instance_id.as_deref()
            && let Some(found) = self.instances.iter().find(|i| i.manifest.id == active_id)
        {
            return Some(found);
        }
        self.instances.first()
    }

    /// 返回当前正在详情页查看的实例。
    pub(crate) fn editing_instance(&self) -> Option<&InstanceRecord> {
        let id = self.editing_instance_id.as_deref()?;
        self.instances.iter().find(|i| i.manifest.id == id)
    }

    /// 返回按当前搜索词与排序方式过滤后的实例列表。
    pub(crate) fn filtered_instances(&self) -> Vec<&InstanceRecord> {
        let kw = self.search_query.trim().to_ascii_lowercase();
        let mut list: Vec<&InstanceRecord> = self
            .instances
            .iter()
            .filter(|inst| {
                kw.is_empty()
                    || inst.manifest.name.to_ascii_lowercase().contains(&kw)
                    || inst.manifest.id.to_ascii_lowercase().contains(&kw)
                    || inst.manifest.mc_version.to_ascii_lowercase().contains(&kw)
            })
            .collect();
        if matches!(self.sort, InstanceSort::Name) {
            list.sort_by_key(|a| a.manifest.name.to_ascii_lowercase());
        }
        list
    }

    /// 切换当前活跃启动实例。
    pub(crate) fn select_instance(&mut self, id: impl Into<String>, cx: &mut Context<Self>) {
        self.active_instance_id = Some(id.into());
        cx.notify();
    }

    /// 进入指定实例详情页。
    pub(crate) fn open_detail(&mut self, id: impl Into<String>, cx: &mut Context<Self>) {
        self.editing_instance_id = Some(id.into());
        self.detail_tab = InstanceDetailTab::Content;
        self.confirm_delete_id = None;
        self.last_export_report = None;
        cx.notify();
    }

    /// 退出实例详情页返回磁贴网格。
    pub(crate) fn close_detail(&mut self, cx: &mut Context<Self>) {
        if self.editing_instance_id.is_some() {
            self.editing_instance_id = None;
            self.confirm_delete_id = None;
            self.last_export_report = None;
            cx.notify();
        }
    }

    /// 切换实例详情页标签。
    pub(crate) fn set_detail_tab(&mut self, tab: InstanceDetailTab, cx: &mut Context<Self>) {
        if self.detail_tab != tab {
            self.detail_tab = tab;
            self.confirm_delete_id = None;
            cx.notify();
        }
    }

    /// 更新搜索词。
    pub(crate) fn set_search(&mut self, query: impl Into<String>, cx: &mut Context<Self>) {
        let next = query.into();
        if self.search_query != next {
            self.search_query = next;
            cx.notify();
        }
    }

    /// 切换排序方式。
    pub(crate) fn toggle_sort(&mut self, cx: &mut Context<Self>) {
        self.sort = match self.sort {
            InstanceSort::LastPlayed => InstanceSort::Name,
            InstanceSort::Name => InstanceSort::LastPlayed,
        };
        cx.notify();
    }

    /// 更新一键启动阶段与进度。
    pub(crate) fn set_launch_phase(
        &mut self,
        phase: LaunchPhase,
        progress: f32,
        cx: &mut Context<Self>,
    ) {
        self.launch_phase = phase;
        self.launch_progress = progress.clamp(0.0, 1.0);
        if matches!(phase, LaunchPhase::Idle) {
            self.launch_cancel = None;
        }
        cx.notify();
    }

    /// 绑定当前启动异步任务与取消令牌。
    pub(crate) fn bind_launch_task(
        &mut self,
        cancel: CancellationToken,
        task: Task<()>,
        cx: &mut Context<Self>,
    ) {
        self.launch_cancel = Some(cancel);
        self._launch_task = Some(task);
        cx.notify();
    }

    /// 取消正在进行中的启动准备流程。
    pub(crate) fn cancel_launch_preparation(&mut self, cx: &mut Context<Self>) {
        if let Some(token) = self.launch_cancel.take() {
            token.cancel();
        }
        self._launch_task = None;
        self.launch_phase = LaunchPhase::Idle;
        self.launch_progress = 0.0;
        cx.notify();
    }

    /// 异步扫描指定方案 A 存储布局下的独立实例列表。
    pub(crate) fn refresh_instances(&mut self, layout: StorageLayout, cx: &mut Context<Self>) {
        self.refresh_instances_and_select(layout, None, cx);
    }

    /// 异步扫描独立实例列表，并在扫描完成后可选自动选中指定实例 ID。
    pub(crate) fn refresh_instances_and_select(
        &mut self,
        layout: StorageLayout,
        select_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = TokioRuntime::spawn(cx, async move {
            tokio::task::spawn_blocking(move || InstanceManager::new(layout).list()).await
        }) else {
            return;
        };

        self.loading = true;
        self.last_error = None;
        cx.notify();

        self._scan_task = Some(
            cx.spawn(async move |weak: WeakEntity<Self>, cx: &mut AsyncApp| {
                let outcome = task.await;
                drop(weak.update(cx, |state, cx| {
                    state.loading = false;
                    match outcome {
                        Ok(Ok(Ok(report))) => {
                            state.instances = report.instances;
                            if let Some(target_id) = select_id
                                && state.instances.iter().any(|i| i.manifest.id == target_id)
                            {
                                state.active_instance_id = Some(target_id);
                            } else if state.active_instance_id.as_deref().is_none_or(|id| {
                                !state.instances.iter().any(|i| i.manifest.id == id)
                            }) {
                                state.active_instance_id =
                                    state.instances.first().map(|inst| inst.manifest.id.clone());
                            }
                            if let Some(edit_id) = state.editing_instance_id.as_deref()
                                && !state.instances.iter().any(|i| i.manifest.id == edit_id)
                            {
                                state.editing_instance_id = None;
                            }
                        }
                        Ok(Ok(Err(err))) => state.last_error = Some(err.to_string()),
                        Ok(Err(err)) => state.last_error = Some(err.to_string()),
                        Err(err) => state.last_error = Some(err.to_string()),
                    }
                    cx.notify();
                }));
            }),
        );
    }

    /// 异步探测托管目录与本机已安装的 Java 运行时列表（合并用户手动导入的自定义路径）。
    pub(crate) fn refresh_javas(&mut self, cx: &mut Context<Self>) {
        let (runtimes_dir, custom_paths) = {
            let config = &cx.global::<crate::app::AppState>().config;
            (
                config.storage_layout().shared_runtimes_dir(),
                config.java.custom_java_paths.clone(),
            )
        };
        let Some(task) = TokioRuntime::spawn(cx, async move {
            tokio::task::spawn_blocking(move || {
                let mut list = detect_all_javas(&runtimes_dir)?;
                for path in custom_paths {
                    if let Some(java) = inspect_java_executable(&path)
                        && !list.iter().any(|j| j.executable == java.executable)
                    {
                        list.push(java);
                    }
                }
                Ok::<_, silex_core::CoreError>(list)
            })
            .await
        }) else {
            return;
        };

        self._java_task = Some(
            cx.spawn(async move |weak: WeakEntity<Self>, cx: &mut AsyncApp| {
                let outcome = task.await;
                drop(weak.update(cx, |state, cx| {
                    if let Ok(Ok(Ok(list))) = outcome {
                        state.javas = list;
                        cx.notify();
                    }
                }));
            }),
        );
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/features/instances/store.rs"]
mod tests;
