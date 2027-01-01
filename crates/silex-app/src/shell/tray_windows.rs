//! Windows 原生系统托盘与单实例互斥唤醒实现（基于 `windows-sys` 与隐藏 `HWND_MESSAGE` 窗口）。
//!
//! 托盘图标仅在进入托盘态时按需启动轻量消息线程，退出托盘或进程关闭时立即注销；
//! 单实例互斥锁与唤醒消息窗口常驻整个进程生命周期，确保再次启动可执行文件时
//! 自动唤醒已有窗口或从托盘恢复，而不拉起第二个进程。

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::ptr::{null, null_mut};
use std::sync::mpsc as std_mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use tokio::sync::mpsc;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowExW, GWLP_USERDATA, GetCursorPos, GetMessageW, GetSystemMetrics,
    GetWindowLongPtrW, HWND_MESSAGE, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, LR_SHARED,
    LoadIconW, LoadImageW, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON, SetForegroundWindow, SetWindowLongPtrW,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP,
    WM_CLOSE, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NCDESTROY, WM_NULL, WM_RBUTTONUP,
    WNDCLASSW,
};

use super::tray::{TrayCommand, TrayLabels};

const WM_TRAY_ICON: u32 = WM_APP + 101;
const WM_ACTIVATE_EXISTING: u32 = WM_APP + 102;
const TRAY_ICON_ID: u32 = 1;
const MENU_ID_SHOW: usize = 1001;
const MENU_ID_QUIT: usize = 1002;
const CLASS_NAME: &str = "SilexLauncherTrayMessageWindow";
const SINGLE_INSTANCE_MUTEX_NAME: &str = "Local\\SilexLauncher.SingleInstance.v1";
const SINGLE_INSTANCE_WINDOW_CLASS: &str = "SilexLauncherSingleInstanceWindow";
const ACTIVATE_RETRY_COUNT: usize = 10;
const ACTIVATE_RETRY_INTERVAL: Duration = Duration::from_millis(40);

/// Windows 单实例命名互斥锁守卫；析构时自动关闭内核互斥体句柄。
pub(crate) struct SingleInstanceGuard {
    handle: HANDLE,
}

impl SingleInstanceGuard {
    /// 尝试抢占应用单实例互斥锁；若已有实例运行中，则唤醒已有实例并返回 `None`。
    pub(crate) fn try_acquire_or_activate() -> Option<Self> {
        Self::try_acquire_or_activate_named(
            SINGLE_INSTANCE_MUTEX_NAME,
            SINGLE_INSTANCE_WINDOW_CLASS,
        )
    }

    fn try_acquire_or_activate_named(mutex_name: &str, window_class: &str) -> Option<Self> {
        let wide_mutex = to_wide_null(mutex_name);
        // SAFETY: `wide_mutex` 为以 NUL 结尾的 UTF-16 字符串，传入 `CreateMutexW` 仅创建或打开命名互斥体。
        let (handle, last_error) = unsafe {
            let handle = CreateMutexW(null(), 0, wide_mutex.as_ptr());
            let err = GetLastError();
            (handle, err)
        };

        if handle.is_null() {
            tracing::warn!(
                error = last_error,
                "CreateMutexW 失败，保守放行当前启动器实例"
            );
            return Some(Self { handle });
        }

        if last_error == ERROR_ALREADY_EXISTS {
            let activated = notify_existing_instance(window_class);
            tracing::info!(
                activated,
                "检测到已有运行中的 SilexLauncher 实例，已尝试唤醒"
            );
            // SAFETY: `handle` 为上方 `CreateMutexW` 返回的有效非空内核句柄。
            unsafe {
                CloseHandle(handle);
            }
            return None;
        }

        Some(Self { handle })
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: `self.handle` 为本守卫独占持有的有效内核句柄，仅在析构时关闭一次。
            unsafe {
                CloseHandle(self.handle);
            }
            self.handle = null_mut();
        }
    }
}

fn notify_existing_instance(window_class: &str) -> bool {
    let wide_class = to_wide_null(window_class);
    for attempt in 0..ACTIVATE_RETRY_COUNT {
        // SAFETY: 传入 `HWND_MESSAGE` 以查找消息专用窗口，`wide_class` 为以 NUL 结尾的 UTF-16 类名。
        let hwnd = unsafe { FindWindowExW(HWND_MESSAGE, null_mut(), wide_class.as_ptr(), null()) };
        if !hwnd.is_null() {
            // SAFETY: `hwnd` 为目标实例的常驻消息窗口，投递自定义应用消息不附带指针载荷。
            let posted = unsafe { PostMessageW(hwnd, WM_ACTIVATE_EXISTING, 0, 0) != 0 };
            if posted {
                return true;
            }
        }
        if attempt + 1 < ACTIVATE_RETRY_COUNT {
            thread::sleep(ACTIVATE_RETRY_INTERVAL);
        }
    }
    false
}

/// 常驻轻量 `HWND_MESSAGE` 单实例唤醒监听句柄；析构时自动关闭窗口并等待线程收尾。
pub(crate) struct InstanceActivator {
    hwnd: isize,
    thread: Option<JoinHandle<()>>,
}

impl InstanceActivator {
    /// 启动常驻唤醒消息线程，返回句柄与唤醒信号接收端。
    pub(crate) fn spawn() -> Result<(Self, mpsc::UnboundedReceiver<()>), String> {
        Self::spawn_with_class(SINGLE_INSTANCE_WINDOW_CLASS)
    }

    fn spawn_with_class(window_class: &str) -> Result<(Self, mpsc::UnboundedReceiver<()>), String> {
        let (tx, rx) = mpsc::unbounded_channel();
        let (ready_tx, ready_rx) = std_mpsc::sync_channel::<Result<isize, String>>(1);
        let class_name = window_class.to_owned();

        let thread = thread::Builder::new()
            .name("silex-instance-activator".to_owned())
            .spawn(move || run_activator_thread(&class_name, tx, &ready_tx))
            .map_err(|err| err.to_string())?;

        match ready_rx.recv() {
            Ok(Ok(hwnd)) => Ok((
                Self {
                    hwnd,
                    thread: Some(thread),
                },
                rx,
            )),
            Ok(Err(err)) => {
                drop(thread.join());
                Err(err)
            }
            Err(_) => {
                drop(thread.join());
                Err("instance activator thread terminated before reporting readiness".to_owned())
            }
        }
    }
}

impl Drop for InstanceActivator {
    fn drop(&mut self) {
        if self.hwnd != 0 {
            // SAFETY: `hwnd` 为本线程创建的单实例唤醒消息窗口，投递 `WM_CLOSE` 仅触发其销毁与线程退出。
            unsafe {
                PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0);
            }
        }
        if let Some(handle) = self.thread.take() {
            drop(handle.join());
        }
    }
}

struct ActivatorContext {
    tx: mpsc::UnboundedSender<()>,
}

fn run_activator_thread(
    window_class: &str,
    tx: mpsc::UnboundedSender<()>,
    ready_tx: &std_mpsc::SyncSender<Result<isize, String>>,
) {
    // SAFETY: 所有 Win32 窗口注册、创建与消息循环均在本专用线程内完成。
    unsafe {
        let hinstance = GetModuleHandleW(null());
        let class_name = to_wide_null(window_class);

        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(activator_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            class_name.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            hinstance,
            null(),
        );
        if hwnd.is_null() {
            drop(ready_tx.send(Err(
                "CreateWindowExW failed for activator window".to_owned(),
            )));
            return;
        }

        let ctx = Box::new(ActivatorContext { tx });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(ctx) as isize);

        drop(ready_tx.send(Ok(hwnd as isize)));

        let mut msg: MSG = core::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe extern "system" fn activator_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: `GWLP_USERDATA` 仅在 `run_activator_thread` 中写入有效 `Box<ActivatorContext>`，
    // 并在 `WM_NCDESTROY` 中回收；对 `ptr.as_ref()` 的借用限制在单次通道发送作用域内，不跨越重入调用。
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ActivatorContext;
        match msg {
            WM_ACTIVATE_EXISTING => {
                if let Some(ctx) = ptr.as_ref()
                    && let Err(err) = ctx.tx.send(())
                {
                    tracing::debug!(error = %err, "单实例唤醒通道已关闭");
                }
                0
            }
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            WM_NCDESTROY => {
                if !ptr.is_null() {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(ptr));
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Windows 托盘图标句柄；析构时自动向消息窗口投递 `WM_CLOSE` 并等待线程收尾。
pub(crate) struct TrayHandle {
    hwnd: isize,
    thread: Option<JoinHandle<()>>,
}

impl TrayHandle {
    /// 启动托盘消息线程并在确认图标挂载成功后返回句柄与命令接收端。
    pub(crate) fn spawn(
        labels: TrayLabels,
    ) -> Result<(Self, mpsc::UnboundedReceiver<TrayCommand>), String> {
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (ready_tx, ready_rx) = std_mpsc::sync_channel::<Result<isize, String>>(1);

        let thread = thread::Builder::new()
            .name("silex-tray".to_owned())
            .spawn(move || run_tray_thread(labels, cmd_tx, &ready_tx))
            .map_err(|err| err.to_string())?;

        match ready_rx.recv() {
            Ok(Ok(hwnd)) => Ok((
                Self {
                    hwnd,
                    thread: Some(thread),
                },
                cmd_rx,
            )),
            Ok(Err(err)) => {
                drop(thread.join());
                Err(err)
            }
            Err(_) => {
                drop(thread.join());
                Err("tray thread terminated before reporting readiness".to_owned())
            }
        }
    }
}

impl Drop for TrayHandle {
    fn drop(&mut self) {
        if self.hwnd != 0 {
            // SAFETY: `hwnd` 为本线程创建的消息窗口，投递 `WM_CLOSE` 仅触发其销毁与线程退出。
            unsafe {
                PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0);
            }
        }
        if let Some(handle) = self.thread.take() {
            drop(handle.join());
        }
    }
}

struct TrayContext {
    tx: mpsc::UnboundedSender<TrayCommand>,
    nid: NOTIFYICONDATAW,
    labels: TrayLabels,
    taskbar_created_msg: u32,
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn write_tip(dst: &mut [u16], text: &str) {
    dst.fill(0);
    if dst.is_empty() {
        return;
    }
    let max_len = dst.len() - 1;
    for (idx, unit) in OsStr::new(text).encode_wide().take(max_len).enumerate() {
        dst[idx] = unit;
    }
}

fn load_tray_icon(hinstance: *mut core::ffi::c_void) -> *mut core::ffi::c_void {
    // SAFETY: `build.rs` 已将 `silex-logo.ico` 编译为资源 ID 1；失败时回退系统默认应用图标。
    unsafe {
        let cx = GetSystemMetrics(SM_CXSMICON);
        let cy = GetSystemMetrics(SM_CYSMICON);
        let icon = LoadImageW(
            hinstance,
            // MAKEINTRESOURCEW(1)：使用无 provenance 的整数资源 ID 指向 `build.rs` 嵌入的图标。
            core::ptr::without_provenance::<u16>(1),
            IMAGE_ICON,
            cx,
            cy,
            LR_DEFAULTCOLOR | LR_SHARED,
        );
        if !icon.is_null() {
            return icon;
        }
        LoadIconW(null_mut(), IDI_APPLICATION)
    }
}

fn run_tray_thread(
    labels: TrayLabels,
    cmd_tx: mpsc::UnboundedSender<TrayCommand>,
    ready_tx: &std_mpsc::SyncSender<Result<isize, String>>,
) {
    // SAFETY: 所有 Win32 窗口创建、托盘挂载与消息循环均在本专用线程内完成。
    unsafe {
        let hinstance = GetModuleHandleW(null());
        let class_name = to_wide_null(CLASS_NAME);

        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(tray_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            class_name.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            hinstance,
            null(),
        );
        if hwnd.is_null() {
            drop(ready_tx.send(Err("CreateWindowExW failed for tray window".to_owned())));
            return;
        }

        let icon = load_tray_icon(hinstance);
        let mut nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY_ICON,
            hIcon: icon,
            ..core::mem::zeroed()
        };
        write_tip(&mut nid.szTip, &labels.tooltip);

        if Shell_NotifyIconW(NIM_ADD, &nid) == 0 {
            DestroyWindow(hwnd);
            drop(ready_tx.send(Err("Shell_NotifyIconW(NIM_ADD) failed".to_owned())));
            return;
        }

        let taskbar_msg_name = to_wide_null("TaskbarCreated");
        let taskbar_created_msg = RegisterWindowMessageW(taskbar_msg_name.as_ptr());

        let ctx = Box::new(TrayContext {
            tx: cmd_tx,
            nid,
            labels,
            taskbar_created_msg,
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(ctx) as isize);

        drop(ready_tx.send(Ok(hwnd as isize)));

        let mut msg: MSG = core::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe fn show_context_menu(
    hwnd: HWND,
    labels: &TrayLabels,
    tx: &mpsc::UnboundedSender<TrayCommand>,
) {
    // SAFETY: 调用方已确保运行于托盘窗口线程，且已提前克隆所需字段，不跨嵌套消息循环持有 `TrayContext` 引用。
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }

        let show_text = to_wide_null(&labels.show);
        let quit_text = to_wide_null(&labels.quit);
        AppendMenuW(menu, MF_STRING, MENU_ID_SHOW, show_text.as_ptr());
        AppendMenuW(menu, MF_STRING, MENU_ID_QUIT, quit_text.as_ptr());

        let mut pt = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut pt) != 0 {
            SetForegroundWindow(hwnd);
            let selected = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                0,
                hwnd,
                null(),
            ) as usize;
            PostMessageW(hwnd, WM_NULL, 0, 0);

            match selected {
                MENU_ID_SHOW => {
                    if let Err(err) = tx.send(TrayCommand::Restore) {
                        tracing::debug!(error = %err, "托盘恢复命令通道已关闭");
                    }
                }
                MENU_ID_QUIT => {
                    if let Err(err) = tx.send(TrayCommand::Quit) {
                        tracing::debug!(error = %err, "托盘退出命令通道已关闭");
                    }
                }
                _ => {}
            }
        }

        DestroyMenu(menu);
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: `GWLP_USERDATA` 仅在 `run_tray_thread` 中写入有效 `Box<TrayContext>`，并在 `WM_NCDESTROY` 中回收。
    // 每次对 `ptr.as_ref()` 的借用均限制在极小作用域内，严禁跨越可能重入消息循环的 Win32 调用。
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut TrayContext;

        let taskbar_nid = ptr.as_ref().and_then(|ctx| {
            (ctx.taskbar_created_msg != 0 && msg == ctx.taskbar_created_msg).then_some(ctx.nid)
        });
        if let Some(nid) = taskbar_nid {
            Shell_NotifyIconW(NIM_ADD, &nid);
            return 0;
        }

        match msg {
            WM_TRAY_ICON => {
                let event = (lparam & 0xFFFF) as u32;
                match event {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                        if let Some(ctx) = ptr.as_ref()
                            && let Err(err) = ctx.tx.send(TrayCommand::Restore)
                        {
                            tracing::debug!(error = %err, "托盘双击恢复命令通道已关闭");
                        }
                    }
                    WM_RBUTTONUP => {
                        // 在进入 `TrackPopupMenu` 嵌套消息循环前克隆所需字段并立即结束
                        // `&TrayContext` 借用，防止重入 `WM_CLOSE` -> `WM_NCDESTROY` 释放
                        // `TrayContext` 后产生悬垂引用。
                        let menu_args =
                            ptr.as_ref().map(|ctx| (ctx.labels.clone(), ctx.tx.clone()));
                        if let Some((labels, tx)) = menu_args {
                            show_context_menu(hwnd, &labels, &tx);
                        }
                    }
                    _ => {}
                }
                0
            }
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                let nid = ptr.as_ref().map(|ctx| ctx.nid);
                if let Some(nid) = nid {
                    Shell_NotifyIconW(NIM_DELETE, &nid);
                }
                PostQuitMessage(0);
                0
            }
            WM_NCDESTROY => {
                if !ptr.is_null() {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(ptr));
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/shell/tray_windows.rs"]
mod tests;
