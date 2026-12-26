//! 账号域状态实体（顶栏头像浮层小菜单 + 添加账号弹窗）。

pub(crate) mod actions;
pub(crate) mod login_flows;
pub(crate) mod skin_cache;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::{Context, RenderImage, Task};
use silex_core::auth::{AccountSummary, PendingYggdrasilSelection, VaultMode};
use silex_skin::SkinTexture;
use uuid::Uuid;

/// 顶栏账号浮层小菜单当前子视图。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AccountMenuView {
    /// 主视图（当前头像、身份副标题、UUID 复制、刷新/移除）。
    #[default]
    Main,
    /// 原地切号子视图（点击 `⇄` 切换）。
    Switch,
}

/// 添加账号模态弹窗中的登录方式标签。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AddAccountTab {
    /// 微软正版（Device Code / PKCE）。
    #[default]
    Microsoft,
    /// Yggdrasil / ALI 外置登录。
    Yggdrasil,
    /// 离线模式（UUIDv3）。
    Offline,
}

/// 微软 Device Code 登录进行中的实时提示态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeviceCodeState {
    /// 展示给用户的一次性设备码。
    pub(crate) user_code: String,
    /// 浏览器验证页面 URL。
    pub(crate) verification_uri: String,
    /// 当前认证阶段提示文案。
    pub(crate) step_label: String,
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
    pub(crate) add_tab: AddAccountTab,
    /// 是否正在执行异步登录或刷新操作。
    pub(crate) busy: bool,
    /// 最近一次账号操作错误摘要（本地化友好文案）。
    pub(crate) last_error: Option<String>,
    /// 微软 Device Code 实时引导状态。
    pub(crate) device_code: Option<DeviceCodeState>,
    /// 微软 PKCE 本地回环等待中的授权链接。
    pub(crate) pkce_authorize_url: Option<String>,
    /// Yggdrasil 多角色待选中间态。
    pub(crate) pending_yggdrasil: Option<PendingYggdrasilSelection>,
    /// 已裁剪的账号头像 `RenderImage` 缓存（按 `record_id` 索引）。
    pub(crate) skin_avatars: HashMap<Uuid, Arc<RenderImage>>,
    /// 已解码的账号原始皮肤纹理缓存（供 3D 衣柜直接复用）。
    pub(crate) skin_textures: HashMap<Uuid, SkinTexture>,
    /// 正在后台拉取皮肤的账号 ID。
    pub(crate) skin_in_flight: HashSet<Uuid>,
    /// 本轮拉取失败的账号 ID（显式刷新后重试）。
    pub(crate) skin_failed: HashSet<Uuid>,
    auth_task: Option<Task<()>>,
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
            add_tab: AddAccountTab::Microsoft,
            busy: false,
            last_error: None,
            device_code: None,
            pkce_authorize_url: None,
            pending_yggdrasil: None,
            skin_avatars: HashMap::new(),
            skin_textures: HashMap::new(),
            skin_in_flight: HashSet::new(),
            skin_failed: HashSet::new(),
            auth_task: None,
        }
    }

    /// 获取指定账号已缓存的头部像素头像。
    pub(crate) fn avatar_image(&self, record_id: Uuid) -> Option<Arc<RenderImage>> {
        self.skin_avatars.get(&record_id).cloned()
    }

    /// 获取指定账号已缓存的原始皮肤纹理。
    pub(crate) fn skin_texture(&self, record_id: Uuid) -> Option<SkinTexture> {
        self.skin_textures.get(&record_id).cloned()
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

    /// 批量替换账号列表与活跃 ID，并清理已删除账号的皮肤缓存。
    pub(crate) fn apply_snapshot(
        &mut self,
        accounts: Vec<AccountSummary>,
        active_account_id: Option<Uuid>,
        vault_mode: VaultMode,
        cx: &mut Context<Self>,
    ) {
        let valid_ids: HashSet<Uuid> = accounts.iter().map(|a| a.record_id).collect();
        self.skin_avatars.retain(|id, _| valid_ids.contains(id));
        self.skin_textures.retain(|id, _| valid_ids.contains(id));
        self.skin_failed.retain(|id| valid_ids.contains(id));
        self.accounts = accounts;
        self.active_account_id = active_account_id;
        self.vault_mode = vault_mode;
        self.keyring_unavailable = matches!(vault_mode, VaultMode::InMemorySession);
        cx.notify();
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
    pub(crate) fn open_add_modal(&mut self, tab: AddAccountTab, cx: &mut Context<Self>) {
        self.menu_open = false;
        self.menu_view = AccountMenuView::Main;
        self.add_tab = tab;
        self.add_modal_open = true;
        self.last_error = None;
        self.pending_yggdrasil = None;
        cx.notify();
    }

    /// 切换添加账号弹窗标签页并清理上一个登录流状态。
    pub(crate) fn set_add_tab(&mut self, tab: AddAccountTab, cx: &mut Context<Self>) {
        if self.add_tab != tab {
            self.cancel_auth_flow(cx);
            self.add_tab = tab;
            self.last_error = None;
            cx.notify();
        }
    }

    /// 关闭添加账号模态弹窗并取消进行中的认证流。
    pub(crate) fn close_add_modal(&mut self, cx: &mut Context<Self>) {
        if self.add_modal_open {
            self.cancel_auth_flow(cx);
            self.add_modal_open = false;
            self.last_error = None;
            cx.notify();
        }
    }

    /// 绑定当前正在进行的异步认证任务（新任务覆盖时自动取消旧任务）。
    pub(crate) fn bind_auth_task(&mut self, task: Task<()>, cx: &mut Context<Self>) {
        self.auth_task = Some(task);
        self.busy = true;
        self.last_error = None;
        cx.notify();
    }

    /// 取消当前进行中的登录流并重置临时状态。
    pub(crate) fn cancel_auth_flow(&mut self, cx: &mut Context<Self>) {
        self.auth_task = None;
        self.busy = false;
        self.device_code = None;
        self.pkce_authorize_url = None;
        self.pending_yggdrasil = None;
        cx.notify();
    }

    /// 标记认证流完成或结束。
    pub(crate) fn finish_auth_flow(&mut self, close_modal: bool, cx: &mut Context<Self>) {
        self.auth_task = None;
        self.busy = false;
        self.device_code = None;
        self.pkce_authorize_url = None;
        self.pending_yggdrasil = None;
        if close_modal {
            self.add_modal_open = false;
            self.last_error = None;
        }
        cx.notify();
    }

    /// 更新错误提示并停止忙碌状态。
    pub(crate) fn fail_auth_flow(
        &mut self,
        error: String,
        keyring_unavailable: bool,
        cx: &mut Context<Self>,
    ) {
        self.auth_task = None;
        self.busy = false;
        self.device_code = None;
        self.pkce_authorize_url = None;
        self.last_error = Some(error);
        if keyring_unavailable {
            self.keyring_unavailable = true;
        }
        cx.notify();
    }
}
