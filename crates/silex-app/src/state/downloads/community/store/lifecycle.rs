//! 社区资源状态实体的路由离页裁剪与生命周期清理方法。

use std::sync::Arc;

use gpui_kit::Context;

use crate::state::downloads::community::installed::InstalledResourcesSnapshot;
use crate::state::downloads::community::store::CommunityStoreState;

impl CommunityStoreState {
    /// 离开下载主路由时裁剪社区状态：取消在途任务、释放图标缓存与详情页数据，保留搜索列表与安装任务状态。
    pub(crate) fn trim_on_route_leave(&mut self, cx: &mut Context<Self>) {
        self.cancel_prefetches();
        self.cancel_detail();
        if self.searching {
            self.cancel_search();
            self.searching = false;
        }
        self.clear_icon_cache(cx);
        self.reset_detail_fields();
        self.installed_snapshot = Arc::new(InstalledResourcesSnapshot::default());
        cx.notify();
    }
}
