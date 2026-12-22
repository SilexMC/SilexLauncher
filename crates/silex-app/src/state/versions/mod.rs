//! 本地实例/版本列表、详情资源扫描、Java 探测缓存与启动阶段状态实体。

pub(crate) mod actions;

use std::path::PathBuf;

use gpui_kit::{AsyncApp, Context, Task, WeakEntity};
use silex_core::config::IsolationPolicy;
use silex_core::instance::{InstanceSummary, scan_instances};
use silex_core::java::{JavaDetector, JavaInstallation, SystemJavaDetector};
use tokio_util::sync::CancellationToken;

use crate::runtime::TokioRuntime;

/// 实例库排序方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum InstanceSort {
    /// 按最后游玩时间/发布顺序排序（默认）。
    #[default]
    LastPlayed,
    /// 按实例名称字母序排序。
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

/// 实例内容筛选分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum InstanceContentFilter {
    /// 全部类型。
    #[default]
    All,
    /// 模组（`mods/`）。
    Mod,
    /// 资源包（`resourcepacks/`）。
    ResourcePack,
    /// 光影包（`shaderpacks/`）。
    ShaderPack,
}

/// 单个本地实例内容条目（模组 / 资源包 / 光影包）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InstanceContentItem {
    /// 条目所属分类。
    pub(crate) kind: InstanceContentFilter,
    /// 去除 `.disabled` 后的展示名称。
    pub(crate) display_name: String,
    /// 实际磁盘文件名。
    pub(crate) file_name: String,
    /// 完整磁盘路径。
    pub(crate) path: PathBuf,
    /// 当前是否处于启用状态。
    pub(crate) enabled: bool,
}

/// 单个本地单人世界存档条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WorldEntry {
    /// 存档文件夹名。
    pub(crate) name: String,
    /// 存档目录完整路径。
    pub(crate) path: PathBuf,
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

/// 本地实例与启动状态实体。
pub(crate) struct VersionStoreState {
    /// 已扫描到的本地实例列表。
    pub(crate) instances: Vec<InstanceSummary>,
    /// 主页当前选中的活跃实例 ID。
    pub(crate) active_instance_id: Option<String>,
    /// 实例页当前进入详情的实例 ID（`None` 时展示磁贴网格）。
    pub(crate) editing_instance_id: Option<String>,
    /// 实例详情页当前激活标签。
    pub(crate) detail_tab: InstanceDetailTab,
    /// 当前详情实例已扫描的内容条目。
    pub(crate) detail_contents: Vec<InstanceContentItem>,
    /// 当前详情实例已扫描的世界存档列表。
    pub(crate) detail_worlds: Vec<WorldEntry>,
    /// 详情页内容筛选分类。
    pub(crate) content_filter: InstanceContentFilter,
    /// 实例列表搜索关键词。
    pub(crate) search_query: String,
    /// 实例列表排序方式。
    pub(crate) sort: InstanceSort,
    /// 待二次确认删除的实例 ID。
    pub(crate) confirm_delete_id: Option<String>,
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

impl VersionStoreState {
    /// 构造默认实例状态。
    pub(crate) fn new() -> Self {
        Self {
            instances: Vec::new(),
            active_instance_id: None,
            editing_instance_id: None,
            detail_tab: InstanceDetailTab::Content,
            detail_contents: Vec::new(),
            detail_worlds: Vec::new(),
            content_filter: InstanceContentFilter::All,
            search_query: String::new(),
            sort: InstanceSort::LastPlayed,
            confirm_delete_id: None,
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

    /// 返回当前正在详情页查看的实例。
    pub(crate) fn editing_instance(&self) -> Option<&InstanceSummary> {
        let id = self.editing_instance_id.as_deref()?;
        self.instances.iter().find(|i| i.id == id)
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
        self.content_filter = InstanceContentFilter::All;
        self.confirm_delete_id = None;
        self.detail_contents.clear();
        self.detail_worlds.clear();
        cx.notify();
    }

    /// 退出实例详情页返回磁贴网格。
    pub(crate) fn close_detail(&mut self, cx: &mut Context<Self>) {
        if self.editing_instance_id.is_some() {
            self.editing_instance_id = None;
            self.confirm_delete_id = None;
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

    /// 切换内容页类型筛选胶囊。
    pub(crate) fn set_content_filter(
        &mut self,
        filter: InstanceContentFilter,
        cx: &mut Context<Self>,
    ) {
        if self.content_filter != filter {
            self.content_filter = filter;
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
                            if state
                                .active_instance_id
                                .as_deref()
                                .is_none_or(|id| !state.instances.iter().any(|i| i.id == id))
                            {
                                state.active_instance_id =
                                    state.instances.first().map(|inst| inst.id.clone());
                            }
                            if let Some(edit_id) = state.editing_instance_id.as_deref()
                                && !state.instances.iter().any(|i| i.id == edit_id)
                            {
                                state.editing_instance_id = None;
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
