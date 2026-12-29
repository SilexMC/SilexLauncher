//! 下载中心主视图实体初始化、订阅绑定与多语言输入框占位符同步。

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext, Context, Window};
use rust_i18n::t;

use crate::app::AppState;
use crate::app::downloads::DownloadStoreGlobal;
use crate::features::community::view::CommunityView;
use crate::features::downloads::page::{
    DownloadsHostState, DownloadsInputState, DownloadsMinecraftViewState,
};
use crate::features::downloads::{DownloadsPage, ManifestAccordions};
use crate::features::instances::InstanceStoreGlobal;

impl DownloadsPage {
    /// 构造下载中心主视图实体，并创建独立的社区子视图实体。
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input = cx
            .new(|cx| InputState::new(window, cx).placeholder(t!("downloads.search").to_string()));
        let instance_name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("downloads.instance_name").to_string())
        });
        let community_view = cx.new(|cx| CommunityView::new(window, cx));

        let downloads = DownloadStoreGlobal::entity(cx);
        let versions = InstanceStoreGlobal::entity(cx);
        let dl_sub = cx.observe(&downloads, |_, _, cx| cx.notify());
        let ver_sub = cx.observe(&versions, |_, _, cx| cx.notify());

        let search_sub = cx.subscribe(&search_input, |_, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value().to_string();
                let dl = DownloadStoreGlobal::entity(cx);
                dl.update(cx, |s, cx| s.set_search(query, cx));
            }
        });

        Self {
            inputs: DownloadsInputState {
                search: search_input,
                instance_name: instance_name_input,
                last_selected_version: None,
            },
            minecraft: DownloadsMinecraftViewState {
                accordions: ManifestAccordions::default(),
                manifest_requested: false,
            },
            host: DownloadsHostState {
                community_view,
                last_locale: cx.global::<AppState>().locale,
                _subscriptions: vec![dl_sub, ver_sub, search_sub],
            },
        }
    }

    /// 当界面语言热切换时，同步刷新原版下载输入框的 placeholder 文本。
    pub(super) fn sync_locale_placeholders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let locale = cx.global::<AppState>().locale;
        if self.host.last_locale == locale {
            return;
        }
        self.host.last_locale = locale;
        for (input, text) in [
            (&self.inputs.search, t!("downloads.search").to_string()),
            (
                &self.inputs.instance_name,
                t!("downloads.instance_name").to_string(),
            ),
        ] {
            input.update(cx, |s, cx| s.set_placeholder(text, window, cx));
        }
    }
}
