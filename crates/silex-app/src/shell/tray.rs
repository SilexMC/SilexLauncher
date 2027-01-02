//! 系统托盘管理与主窗口隐藏/重建协调层。
//!
//! 为降低游戏运行期间的启动器内存占用，进入托盘时不会仅调用 `minimize_window()`
//! 或隐藏窗口，而是先创建系统托盘图标，再真正销毁 GPUI 主窗口以释放 D3D11/GPU
//! 上下文、SwapChain、视图树与大部分缓存，并主动触发 `mimalloc` 空闲页回收；
//! 用户点击托盘图标或游戏进程退出时，再按需重新打开主窗口。

#[cfg(target_os = "windows")]
use gpui_kit::Task;
use gpui_kit::component::TitleBar;
use gpui_kit::{
    App, AppContext, BorrowAppContext, Global, TaskExt, Window, WindowBounds, WindowOptions,
};
#[cfg(target_os = "windows")]
use rust_i18n::t;
use silex_core::config::CloseWindowAction;

use crate::app::AppState;
use crate::shell::LauncherShell;
use crate::ui::theme::LayoutTokens;

#[cfg(target_os = "windows")]
use super::tray_windows as windows;

/// 托盘菜单与提示文本（在主线程根据当前语言环境构建）。
#[cfg(target_os = "windows")]
#[derive(Debug, Clone)]
pub(crate) struct TrayLabels {
    pub(crate) tooltip: String,
    pub(crate) show: String,
    pub(crate) quit: String,
}

#[cfg(target_os = "windows")]
impl TrayLabels {
    fn from_locale() -> Self {
        Self {
            tooltip: t!("tray.tooltip").to_string(),
            show: t!("tray.show").to_string(),
            quit: t!("tray.quit").to_string(),
        }
    }
}

/// 托盘图标回传给 GPUI 主线程的命令。
#[cfg(target_os = "windows")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrayCommand {
    /// 恢复并显示主窗口。
    Restore,
    /// 完全退出启动器。
    Quit,
}

/// 全局托盘状态（挂载于 GPUI `App` 全局上下文）。
#[derive(Default)]
struct TrayState {
    in_tray: bool,
    quitting: bool,
    #[cfg(target_os = "windows")]
    handle: Option<windows::TrayHandle>,
    #[cfg(target_os = "windows")]
    _listener: Option<Task<()>>,
    #[cfg(target_os = "windows")]
    activator: Option<windows::InstanceActivator>,
    #[cfg(target_os = "windows")]
    _activator_listener: Option<Task<()>>,
}

impl Global for TrayState {}

/// 初始化托盘子系统并注册应用退出与末窗关闭守卫。
///
/// 应用使用 `QuitMode::Explicit` 以支持托盘态销毁全部窗口而不退出进程；
/// 当非托盘态关闭最后一个窗口（如按下 Alt+F4）时，仍主动调用 `cx.quit()`
/// 保持与桌面端默认体验一致。
pub(crate) fn init(cx: &mut App) {
    cx.set_global(TrayState::default());

    #[cfg(target_os = "windows")]
    match windows::InstanceActivator::spawn() {
        Ok((activator, mut rx)) => {
            let task = cx.spawn(async move |cx| {
                while rx.recv().await.is_some() {
                    cx.update(restore_from_tray);
                }
            });
            cx.update_global::<TrayState, _>(|state, _| {
                state.activator = Some(activator);
                state._activator_listener = Some(task);
            });
        }
        Err(err) => {
            tracing::warn!(%err, "failed to start Windows single-instance activator");
        }
    }

    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() && !is_in_tray(cx) {
            cx.quit();
        }
    })
    .detach();

    cx.on_app_quit(|cx| {
        mark_quitting(cx);
        shutdown(cx);
        async {}
    })
    .detach();
}

/// 打开主窗口（供冷启动与托盘恢复共用）。
pub(crate) fn open_main_window(cx: &mut App) {
    let window_size = LayoutTokens::resolve_window_size_for_primary_display(
        (LayoutTokens::WINDOW_W, LayoutTokens::WINDOW_H),
        (LayoutTokens::WINDOW_MIN_W, LayoutTokens::WINDOW_MIN_H),
        cx,
    );
    let window_options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, window_size.initial, cx)),
        window_min_size: Some(window_size.min),
        titlebar: Some(TitleBar::title_bar_options()),
        ..WindowOptions::default()
    };

    gpui_kit::open_window(window_options, cx, move |window, cx| {
        window.on_window_should_close(cx, |window, cx| {
            if is_in_tray(cx) || is_quitting(cx) {
                return true;
            }
            let action = cx
                .try_global::<AppState>()
                .map(|app| app.config.close_window_action)
                .unwrap_or_default();
            match action {
                CloseWindowAction::HideToTray => {
                    cx.defer(hide_to_tray);
                    false
                }
                CloseWindowAction::Minimize => {
                    window.minimize_window();
                    false
                }
                CloseWindowAction::Quit => {
                    mark_quitting(cx);
                    shutdown(cx);
                    true
                }
            }
        });

        cx.new(|cx| LauncherShell::new(window, cx))
    })
    .detach_and_log_err(cx);
}

/// 响应自定义标题栏关闭按钮点击，按全局 `close_window_action` 策略执行对应动作。
pub(crate) fn handle_close_button(window: &mut Window, cx: &mut App) {
    let action = cx
        .try_global::<AppState>()
        .map(|app| app.config.close_window_action)
        .unwrap_or_default();
    match action {
        CloseWindowAction::HideToTray => {
            // 推迟到当前窗口点击事件借用结束后再执行，避免重入 window.update 失败。
            cx.defer(hide_to_tray);
        }
        CloseWindowAction::Minimize => {
            window.minimize_window();
        }
        CloseWindowAction::Quit => {
            mark_quitting(cx);
            shutdown(cx);
            cx.quit();
        }
    }
}

/// 返回应用当前是否处于退出流程中。
fn is_quitting(cx: &App) -> bool {
    cx.try_global::<TrayState>()
        .is_some_and(|state| state.quitting)
}

/// 标记应用进入退出流程（放行后续窗口销毁，不再拦截收纳至托盘）。
fn mark_quitting(cx: &mut App) {
    if cx.has_global::<TrayState>() {
        cx.update_global::<TrayState, _>(|state, _| {
            state.quitting = true;
        });
    }
}

/// 返回启动器当前是否已收纳到系统托盘。
pub(crate) fn is_in_tray(cx: &App) -> bool {
    cx.try_global::<TrayState>()
        .is_some_and(|state| state.in_tray)
}

/// 将主窗口收纳到系统托盘并释放窗口与渲染资源。
///
/// 在 Windows 上先挂载原生系统托盘图标，成功后再销毁主窗口并回收空闲堆页；
/// 若平台不支持或托盘创建失败，则安全回退到最小化窗口，避免用户丢失入口。
pub(crate) fn hide_to_tray(cx: &mut App) {
    if is_in_tray(cx) {
        return;
    }

    #[cfg(target_os = "windows")]
    {
        let labels = TrayLabels::from_locale();
        match windows::TrayHandle::spawn(labels) {
            Ok((handle, rx)) => {
                let task = cx.spawn(async move |cx| {
                    let mut rx = rx;
                    if let Some(cmd) = rx.recv().await {
                        match cmd {
                            TrayCommand::Restore => {
                                cx.update(restore_from_tray);
                            }
                            TrayCommand::Quit => {
                                cx.update(|cx| {
                                    mark_quitting(cx);
                                    shutdown(cx);
                                    cx.quit();
                                });
                            }
                        }
                    }
                });

                cx.update_global::<TrayState, _>(|state, _| {
                    state.in_tray = true;
                    state.handle = Some(handle);
                    state._listener = Some(task);
                });

                // 推迟到当前事件循环帧末尾再销毁窗口，防止调用方正持有窗口可变借用导致重入失败。
                cx.defer(|cx| {
                    if !is_in_tray(cx) {
                        return;
                    }
                    for window in cx.windows() {
                        if let Err(err) = window.update(cx, |_, window, _| {
                            window.remove_window();
                        }) {
                            tracing::warn!(%err, "failed to remove window when hiding to tray");
                        }
                    }
                });

                // 在窗口与页面实体完成析构后，主动归还空闲堆页以压低常驻内存。
                crate::infra::runtime::TokioRuntime::spawn_detached(cx, async {
                    tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                    crate::infra::allocator::collect(true);
                });
                return;
            }
            Err(err) => {
                tracing::warn!(%err, "failed to create Windows tray icon; falling back to minimize");
            }
        }
    }

    cx.defer(|cx| {
        for window in cx.windows() {
            if let Err(err) = window.update(cx, |_, window, _| {
                window.minimize_window();
            }) {
                tracing::warn!(%err, "failed to minimize window in tray fallback");
            }
        }
    });
}

/// 从系统托盘恢复并重建主窗口（若已有窗口则直接激活至前台）。
pub(crate) fn restore_from_tray(cx: &mut App) {
    let was_in_tray = cx.try_global::<TrayState>().is_some_and(|s| s.in_tray);
    if !was_in_tray && !cx.windows().is_empty() {
        activate_existing_windows(cx);
        cx.activate(true);
        return;
    }

    if cx.has_global::<TrayState>() {
        cx.update_global::<TrayState, _>(|state, _| {
            state.in_tray = false;
            #[cfg(target_os = "windows")]
            {
                state._listener = None;
                state.handle = None;
            }
        });
    }

    if cx.windows().is_empty() {
        open_main_window(cx);
    } else {
        activate_existing_windows(cx);
    }
    cx.activate(true);
}

/// 将当前所有已打开窗口激活至前台（兼容最小化或后台遮挡态）。
fn activate_existing_windows(cx: &mut App) {
    for window in cx.windows() {
        if let Err(err) = window.update(cx, |_, window, _| {
            window.activate_window();
        }) {
            tracing::warn!(%err, "failed to activate existing window");
        }
    }
}

/// 移除托盘图标并停止后台托盘与单实例唤醒消息线程（应用退出时调用）。
pub(crate) fn shutdown(cx: &mut App) {
    if cx.has_global::<TrayState>() {
        cx.update_global::<TrayState, _>(|state, _| {
            state.in_tray = false;
            #[cfg(target_os = "windows")]
            {
                state._listener = None;
                state.handle = None;
                state._activator_listener = None;
                state.activator = None;
            }
        });
    }
}
