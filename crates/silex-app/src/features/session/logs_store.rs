//! 实时脱敏日志环形缓冲区与跨窗口共享 `LogStore`。
//!
//! 严格仅消费经 `silex-core` [`LogSanitizer`] 脱敏后的 [`GameLogEvent`]，
//! 内置 5,000 行有界环形缓冲区与 60 ms 批量节流合流，供主窗口与独立日志窗口共享。

use std::collections::VecDeque;
use std::path::PathBuf;

use gpui_kit::{App, AsyncApp, Context, Task, WeakEntity};
use rust_i18n::t;
use silex_core::launch::{GameLogEvent, GameLogLevel, LogStream, ProcessExitStatus, ProcessHandle};
use tokio::sync::mpsc;

use super::LogStoreGlobal;
use crate::infra::runtime::TokioRuntime;
use crate::infra::runtime::throttle::{
    DEFAULT_MAX_BATCH_SIZE, DEFAULT_THROTTLE_INTERVAL, ThrottledReceiver, throttled_channel,
};
use crate::state::{AppState, ToastKind};

/// 环形日志缓冲区默认最大保留行数。
pub(crate) const MAX_LOG_LINES: usize = 5_000;

/// 单条已脱敏日志展示记录。
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) struct LogEntry {
    /// 递增序号（从 1 开始）。
    pub(crate) id: u64,
    /// 日志严重级别。
    pub(crate) level: GameLogLevel,
    /// 来源输出流（stdout / stderr）。
    pub(crate) stream: LogStream,
    /// 已脱敏的日志正文。
    pub(crate) message: String,
}

/// 日志视图过滤与滚底设置。
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) struct LogFilter {
    /// 仅展示指定级别（`None` 表示展示全部）。
    pub(crate) level: Option<GameLogLevel>,
    /// 大小写不敏感关键词过滤。
    pub(crate) keyword: String,
    /// 是否启用新日志自动滚底。
    pub(crate) auto_scroll: bool,
}

impl Default for LogFilter {
    fn default() -> Self {
        Self {
            level: None,
            keyword: String::new(),
            auto_scroll: true,
        }
    }
}

impl LogFilter {
    /// 判断指定日志条目是否满足当前过滤条件。
    pub(crate) fn matches(&self, entry: &LogEntry) -> bool {
        if let Some(target_level) = self.level
            && entry.level != target_level
        {
            return false;
        }
        let kw = self.keyword.trim();
        if kw.is_empty() {
            return true;
        }
        entry
            .message
            .to_ascii_lowercase()
            .contains(&kw.to_ascii_lowercase())
    }
}

/// 固定容量上限的环形日志缓冲区（默认 5,000 行）。
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub(crate) struct LogRingBuffer {
    entries: VecDeque<LogEntry>,
    capacity: usize,
    next_id: u64,
    dropped_count: u64,
}

#[allow(dead_code)]
impl LogRingBuffer {
    /// 创建指定容量的环形日志缓冲区（容量至少为 1）。
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            entries: VecDeque::with_capacity(cap.min(256)),
            capacity: cap,
            next_id: 1,
            dropped_count: 0,
        }
    }

    /// 追加单条已脱敏事件，超出容量时自动淘汰最旧记录。
    pub(crate) fn push(&mut self, event: GameLogEvent) {
        if self.entries.len() >= self.capacity {
            self.entries.pop_front();
            self.dropped_count = self.dropped_count.saturating_add(1);
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.entries.push_back(LogEntry {
            id,
            level: event.level,
            stream: event.stream,
            message: event.message,
        });
    }

    /// 批量追加已脱敏事件。
    pub(crate) fn push_batch(&mut self, events: impl IntoIterator<Item = GameLogEvent>) {
        for event in events {
            self.push(event);
        }
    }

    /// 清空全部缓存日志与淘汰计数。
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.dropped_count = 0;
    }

    /// 当前保留的日志条数。
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// 缓冲区是否为空。
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 缓冲区最大容量上限。
    pub(crate) fn capacity(&self) -> usize {
        self.capacity
    }

    /// 因超出容量而被淘汰的历史日志条数。
    pub(crate) fn dropped_count(&self) -> u64 {
        self.dropped_count
    }

    /// 按过滤条件收集匹配条目的切片引用列表。
    pub(crate) fn filtered(&self, filter: &LogFilter) -> Vec<&LogEntry> {
        self.entries
            .iter()
            .filter(|entry| filter.matches(entry))
            .collect()
    }

    /// 导出全部已脱敏日志为纯文本（供一键复制与导出文件）。
    pub(crate) fn export_plain_text(&self) -> String {
        let mut out = String::with_capacity(self.entries.len().saturating_mul(64));
        for entry in &self.entries {
            let level = match entry.level {
                GameLogLevel::Info => "INFO",
                GameLogLevel::Warn => "WARN",
                GameLogLevel::Error => "ERROR",
                GameLogLevel::Debug => "DEBUG",
                GameLogLevel::Unknown => "LOG",
            };
            out.push('[');
            out.push_str(level);
            out.push_str("] ");
            out.push_str(&entry.message);
            out.push('\n');
        }
        out
    }
}

/// 跨窗口共享的实时脱敏日志状态实体。
#[allow(dead_code)]
pub(crate) struct LogStore {
    /// 5,000 行环形缓冲区。
    pub(crate) buffer: LogRingBuffer,
    /// 当前过滤与自动滚底状态。
    pub(crate) filter: LogFilter,
    /// 当前托管游戏进程 PID（运行中时为 `Some`）。
    pub(crate) running_pid: Option<u32>,
    /// 最近一次游戏进程退出码。
    pub(crate) last_exit_code: Option<i32>,
    active_handle: Option<ProcessHandle>,
    _pump_task: Option<Task<()>>,
}

#[allow(dead_code)]
impl LogStore {
    /// 构造默认 5,000 行容量的日志状态实体。
    pub(crate) fn new() -> Self {
        Self {
            buffer: LogRingBuffer::with_capacity(MAX_LOG_LINES),
            filter: LogFilter::default(),
            running_pid: None,
            last_exit_code: None,
            active_handle: None,
            _pump_task: None,
        }
    }

    /// 批量合流追加脱敏日志并触发单次 `cx.notify()`。
    pub(crate) fn append_batch(&mut self, events: Vec<GameLogEvent>, cx: &mut Context<Self>) {
        if events.is_empty() {
            return;
        }
        self.buffer.push_batch(events);
        cx.notify();
    }

    /// 清空当前日志面板内容。
    pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
        self.buffer.clear();
        cx.notify();
    }

    /// 切换日志级别过滤。
    pub(crate) fn set_level_filter(&mut self, level: Option<GameLogLevel>, cx: &mut Context<Self>) {
        if self.filter.level != level {
            self.filter.level = level;
            cx.notify();
        }
    }

    /// 更新关键词搜索过滤。
    pub(crate) fn set_keyword(&mut self, keyword: impl Into<String>, cx: &mut Context<Self>) {
        let next = keyword.into();
        if self.filter.keyword != next {
            self.filter.keyword = next;
            cx.notify();
        }
    }

    /// 切换自动滚底开关。
    pub(crate) fn set_auto_scroll(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.filter.auto_scroll != enabled {
            self.filter.auto_scroll = enabled;
            cx.notify();
        }
    }

    /// 是否存在运行中的托管游戏进程。
    pub(crate) fn is_process_running(&self) -> bool {
        self.active_handle
            .as_ref()
            .is_some_and(ProcessHandle::is_running)
    }

    /// 强杀当前运行中的游戏进程（幂等，派发至 Tokio 异步执行）。
    pub(crate) fn kill_running_process(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.active_handle.take() {
            self.running_pid = None;
            if let Some(rt) = TokioRuntime::handle(cx) {
                rt.spawn(async move {
                    let _ = handle.kill().await;
                    let _ = handle.wait().await;
                });
            }
            cx.notify();
        }
    }

    /// 记录进程已退出并清理活跃句柄。
    pub(crate) fn mark_process_exited(&mut self, exit_code: Option<i32>, cx: &mut Context<Self>) {
        self.running_pid = None;
        self.last_exit_code = exit_code;
        self.active_handle = None;
        cx.notify();
    }

    /// 挂载运行中的游戏进程句柄与脱敏日志流，启动 60 ms 节流合流泵并在退出时回调。
    pub(crate) fn attach_process(
        &mut self,
        handle: ProcessHandle,
        mut source_rx: mpsc::Receiver<GameLogEvent>,
        on_exit: impl FnOnce(Option<ProcessExitStatus>, &mut AsyncApp) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.running_pid = handle.pid();
        self.last_exit_code = None;
        self.active_handle = Some(handle);

        let (tx, rx) = throttled_channel::<GameLogEvent>(2048);
        if let Some(tokio_handle) = TokioRuntime::handle(cx) {
            tokio_handle.spawn(async move {
                while let Some(event) = source_rx.recv().await {
                    if !tx.try_send(event) && tx.is_closed() {
                        break;
                    }
                }
            });
        }

        self._pump_task = Some(
            cx.spawn(async move |weak: WeakEntity<Self>, cx: &mut AsyncApp| {
                pump_log_batches(weak.clone(), rx, cx).await;
                let pending_handle = weak
                    .update(cx, |store, _| store.active_handle.take())
                    .ok()
                    .flatten();
                let exit_status = if let Some(handle) = pending_handle {
                    let wait_task =
                        cx.update(|cx| TokioRuntime::spawn(cx, async move { handle.wait().await }));
                    if let Some(task) = wait_task {
                        task.await.ok().and_then(Result::ok)
                    } else {
                        None
                    }
                } else {
                    None
                };
                let _ = weak.update(cx, |store, cx| {
                    store.mark_process_exited(exit_status.as_ref().and_then(|s| s.exit_code), cx);
                });
                on_exit(exit_status, cx);
            }),
        );
        cx.notify();
    }
}

async fn pump_log_batches(
    weak: WeakEntity<LogStore>,
    mut rx: ThrottledReceiver<GameLogEvent>,
    cx: &mut AsyncApp,
) {
    let executor = cx.background_executor().clone();
    while let Some(batch) = rx
        .recv_batch(&executor, DEFAULT_THROTTLE_INTERVAL, DEFAULT_MAX_BATCH_SIZE)
        .await
    {
        let updated = weak.update(cx, |store, cx| {
            store.append_batch(batch, cx);
        });
        if updated.is_err() {
            break;
        }
    }
}

/// 将当前经 `LogSanitizer` 脱敏后的全部日志异步写入目标文件并发送结果 Toast。
pub(crate) fn export_sanitized_logs_to_path(cx: &mut App, target_path: PathBuf) {
    let content = LogStoreGlobal::entity(cx)
        .read(cx)
        .buffer
        .export_plain_text();

    let Some(write_task) = TokioRuntime::spawn(cx, async move {
        tokio::task::spawn_blocking(move || std::fs::write(&target_path, content)).await
    }) else {
        AppState::push_toast(
            cx,
            ToastKind::Error,
            t!("errors.runtime_unavailable").to_string(),
        );
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = write_task.await;
        cx.update(|cx| match outcome {
            Ok(Ok(Ok(()))) => {
                AppState::push_toast(
                    cx,
                    ToastKind::Success,
                    t!("logs.exported_toast").to_string(),
                );
            }
            Ok(Ok(Err(err))) => {
                AppState::push_toast(
                    cx,
                    ToastKind::Error,
                    format!("{}: {err}", t!("logs.export_failed")),
                );
            }
            _ => {}
        });
    })
    .detach();
}
