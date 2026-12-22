//! 账号域状态实体（顶栏头像浮层小菜单 + 添加账号弹窗）。

use gpui_kit::Context;
use silex_core::auth::{AccountKind, AccountSummary, VaultMode};
use uuid::Uuid;

/// 顶栏账号浮层小菜单当前子视图。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(dead_code)]
pub(crate) enum AccountMenuView {
    /// 主视图（当前头像、身份副标题、UUID 复制、刷新/移除）。
    #[default]
    Main,
    /// 原地切号子视图（点击 `⇄` 切换）。
    Switch,
}

/// 账号管理状态实体。
#[allow(dead_code)]
pub(crate) struct AccountStoreState {
    /// 已保存的非敏感账号摘要列表。
    pub(crate) accounts: Vec<AccountSummary>,
    /// 当前活跃账号记录 ID。
    pub(crate) active_account_id: Option<Uuid>,
    /// 当前凭据库运行模式（原生 OS Keyring 或内存降级会话）。
    pub(crate) vault_mode: VaultMode,
    /// 是否因 OS Keyring 不可用处于内存会话提示状态。
    pub(crate) keyring_unavailable: bool,
    /// 顶栏账号浮层是否展开。
    pub(crate) menu_open: bool,
    /// 顶栏账号浮层当前子视图。
    pub(crate) menu_view: AccountMenuView,
    /// 添加账号模态弹窗是否打开。
    pub(crate) add_modal_open: bool,
    /// 添加账号弹窗当前选中的登录方式标签。
    pub(crate) add_tab: AccountKind,
    /// 是否正在执行异步登录或刷新操作。
    pub(crate) busy: bool,
    /// 最近一次账号操作错误摘要（用于状态反馈）。
    pub(crate) last_error: Option<String>,
}

#[allow(dead_code)]
impl AccountStoreState {
    /// 构造默认空闲账号状态。
    pub(crate) fn new() -> Self {
        Self {
            accounts: Vec::new(),
            active_account_id: None,
            vault_mode: VaultMode::Persistent,
            keyring_unavailable: false,
            menu_open: false,
            menu_view: AccountMenuView::Main,
            add_modal_open: false,
            add_tab: AccountKind::Microsoft,
            busy: false,
            last_error: None,
        }
    }

    /// 返回当前活跃账号摘要（若未显式指定则回落至首项）。
    pub(crate) fn active_account(&self) -> Option<&AccountSummary> {
        if let Some(active_id) = self.active_account_id
            && let Some(found) = self.accounts.iter().find(|a| a.record_id == active_id)
        {
            return Some(found);
        }
        self.accounts.first()
    }

    /// 批量替换账号列表与活跃 ID。
    pub(crate) fn apply_snapshot(
        &mut self,
        accounts: Vec<AccountSummary>,
        active_account_id: Option<Uuid>,
        vault_mode: VaultMode,
        cx: &mut Context<Self>,
    ) {
        self.accounts = accounts;
        self.active_account_id = active_account_id;
        self.vault_mode = vault_mode;
        self.keyring_unavailable = matches!(vault_mode, VaultMode::InMemorySession);
        cx.notify();
    }

    /// 切换当前活跃账号并收起浮层回到主视图。
    pub(crate) fn select_active(&mut self, account_id: Uuid, cx: &mut Context<Self>) {
        if self.accounts.iter().any(|a| a.record_id == account_id) {
            self.active_account_id = Some(account_id);
            self.menu_view = AccountMenuView::Main;
            self.menu_open = false;
            cx.notify();
        }
    }

    /// 开关顶栏账号浮层菜单。
    pub(crate) fn toggle_menu(&mut self, cx: &mut Context<Self>) {
        self.menu_open = !self.menu_open;
        if !self.menu_open {
            self.menu_view = AccountMenuView::Main;
        }
        cx.notify();
    }

    /// 关闭顶栏账号浮层菜单。
    pub(crate) fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu_open {
            self.menu_open = false;
            self.menu_view = AccountMenuView::Main;
            cx.notify();
        }
    }

    /// 切换账号浮层子视图（主视图 <-> 切号视图）。
    pub(crate) fn set_menu_view(&mut self, view: AccountMenuView, cx: &mut Context<Self>) {
        if self.menu_view != view {
            self.menu_view = view;
            cx.notify();
        }
    }

    /// 打开添加账号模态弹窗。
    pub(crate) fn open_add_modal(&mut self, tab: AccountKind, cx: &mut Context<Self>) {
        self.menu_open = false;
        self.menu_view = AccountMenuView::Main;
        self.add_tab = tab;
        self.add_modal_open = true;
        self.last_error = None;
        cx.notify();
    }

    /// 关闭添加账号模态弹窗。
    pub(crate) fn close_add_modal(&mut self, cx: &mut Context<Self>) {
        if self.add_modal_open {
            self.add_modal_open = false;
            cx.notify();
        }
    }

    /// 设置异步操作忙碌状态。
    pub(crate) fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        if self.busy != busy {
            self.busy = busy;
            cx.notify();
        }
    }

    /// 记录最近一次错误信息。
    pub(crate) fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.last_error = error;
        cx.notify();
    }
}
