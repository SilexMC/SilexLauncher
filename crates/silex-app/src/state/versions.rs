//! 本地实例/版本列表、Java 探测缓存与启动阶段状态实体。

use std::path::PathBuf;

use gpui_kit::{AsyncApp, Context, Task, WeakEntity};
use silex_core::config::IsolationPolicy;
use silex_core::instance::{InstanceSummary, scan_instances};
use silex_core::java::{JavaDetector, JavaInstallation, SystemJavaDetector};
use tokio_util::sync::CancellationToken;

use crate::runtime::TokioRuntime;

/// 实例库排序方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(dead_code)]
pub(crate) enum InstanceSort {
    /// 按最后游玩时间排序（默认）。
    #[default]
    LastPlayed,
    /// 按实例名称字母序排序。
    Name,
}

/// 实例详情页四个子标签。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(dead_code)]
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
#[allow(dead_code)]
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

/// 本地实例与启动状态实体。
#[allow(dead_code)]
pub(crate) struct VersionStoreState {
    /// 已扫描到的本地实例列表。
    pub(crate) instances: Vec<InstanceSummary>,
    /// 主页当前选中的活跃实例 ID。
    pub(crate) active_instance_id: Option<String>,
    /// 实例页当前进入详情的实例 ID（`None` 时展示磁贴网格）。
    pub(crate) editing_instance_id: Option<String>,
    /// 实例详情页当前激活标签。
    pub(crate) detail_tab: InstanceDetailTab,
    /// 实例列表搜索关键词。
    pub(crate) search_query: String,
    /// 实例列表排序方式。
    pub(crate) sort: InstanceSort,
    /// 当前启动阶段。
    pub(crate) launch_phase: LaunchPhase,
    /// 当前启动准备进度（0.0–1.0）。
    pub(crate) launch_progress: f32,
    /// 自动探测到的本机 Java 运行时列表。
    pub(crate) javas: Vec<JavaInstallation>,
    /// 是否正在扫描实例或探测 Java。
    pub(crate) loading: bool,
    /// 最近一次扫描或启动错误信息。
    pub(crate) last_error: Option<String>,
    /// 当前启动准备流程的取消令牌。
    pub(crate) launch_cancel: Option<CancellationToken>,
    _scan_task: Option<Task<()>>,
    _java_task: Option<Task<()>>,
    _launch_task: Option<Task<()>>,
}

#[allow(dead_code)]
impl VersionStoreState {
    /// 构造默认实例状态。
    pub(crate) fn new() -> Self {
        Self {
            instances: Vec::new(),
            active_instance_id: None,
            editing_instance_id: None,
            detail_tab: InstanceDetailTab::Content,
            search_query: String::new(),
            sort: InstanceSort::LastPlayed,
            launch_phase: LaunchPhase::Idle,
            launch_progress: 0.0,
            javas: Vec::new(),
            loading: false,
            last_error: None,
            launch_cancel: None,
            _scan_task: None,
            _java_task: None,
            _launch_task: None,
        }
    }

    /// 返回当前活跃实例（未显式选中时回落至首项）。
    pub(crate) fn active_instance(&self) -> Option<&InstanceSummary> {
        if let Some(active_id) = self.active_instance_id.as_deref()
            && let Some(found) = self.instances.iter().find(|i| i.id == active_id)
        {
            return Some(found);
        }
        self.instances.first()
    }

    /// 返回按当前搜索词与排序方式过滤后的实例列表。
    pub(crate) fn filtered_instances(&self) -> Vec<&InstanceSummary> {
        let kw = self.search_query.trim().to_ascii_lowercase();
        let mut list: Vec<&InstanceSummary> = self
            .instances
            .iter()
            .filter(|inst| kw.is_empty() || inst.id.to_ascii_lowercase().contains(&kw))
            .collect();
        if matches!(self.sort, InstanceSort::Name) {
            list.sort_by_key(|a| a.id.to_ascii_lowercase());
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
        cx.notify();
    }

    /// 退出实例详情页返回磁贴网格。
    pub(crate) fn close_detail(&mut self, cx: &mut Context<Self>) {
        if self.editing_instance_id.is_some() {
            self.editing_instance_id = None;
            cx.notify();
        }
    }

    /// 切换实例详情页标签。
    pub(crate) fn set_detail_tab(&mut self, tab: InstanceDetailTab, cx: &mut Context<Self>) {
        if self.detail_tab != tab {
            self.detail_tab = tab;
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

    /// 异步扫描指定 `.minecraft` 目录下的本地版本/实例。
    pub(crate) fn refresh_instances(
        &mut self,
        mc_root: PathBuf,
        isolation: IsolationPolicy,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = TokioRuntime::spawn(cx, async move {
            tokio::task::spawn_blocking(move || scan_instances(&mc_root, isolation)).await
        }) else {
            return;
        };

        self.loading = true;
        self.last_error = None;
        cx.notify();

        self._scan_task = Some(
            cx.spawn(async move |weak: WeakEntity<Self>, cx: &mut AsyncApp| {
                let outcome = task.await;
                let _ = weak.update(cx, |state, cx| {
                    state.loading = false;
                    match outcome {
                        Ok(Ok(Ok(report))) => {
                            state.instances = report.instances;
                            if state.active_instance_id.is_none() {
                                state.active_instance_id =
                                    state.instances.first().map(|inst| inst.id.clone());
                            }
                        }
                        Ok(Ok(Err(err))) => state.last_error = Some(err.to_string()),
                        Ok(Err(err)) => state.last_error = Some(err.to_string()),
                        Err(err) => state.last_error = Some(err.to_string()),
                    }
                    cx.notify();
                });
            }),
        );
    }

    /// 异步探测本机已安装的 Java 运行时列表。
    pub(crate) fn refresh_javas(&mut self, cx: &mut Context<Self>) {
        let Some(task) = TokioRuntime::spawn(cx, async move {
            tokio::task::spawn_blocking(|| SystemJavaDetector.detect()).await
        }) else {
            return;
        };

        self._java_task = Some(
            cx.spawn(async move |weak: WeakEntity<Self>, cx: &mut AsyncApp| {
                let outcome = task.await;
                let _ = weak.update(cx, |state, cx| {
                    if let Ok(Ok(Ok(list))) = outcome {
                        state.javas = list;
                        cx.notify();
                    }
                });
            }),
        );
    }
}
