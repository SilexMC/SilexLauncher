//! 社区资源状态实体的路由离页裁剪与生命周期清理方法。

use std::sync::Arc;

use gpui_kit::Context;

use crate::features::community::core::installed::InstalledResourcesSnapshot;
use crate::features::community::core::store::CommunityStoreState;

impl CommunityStoreState {
    /// 清理社区 L1 内存热缓存与悬停短期内存热槽（离页 GC 与设置页清空远程缓存时调用）。
    pub(crate) fn clear_memory_caches(&mut self) {
        self.prefetch.l1_cache.clear();
        self.prefetch.registry.clear_hover_hot_slots();
    }

    /// 离开下载主路由时裁剪社区状态：取消在途任务、释放图标缓存、L1 热缓存、悬停热槽与详情页数据，
    /// 保留搜索列表与安装任务状态。
    pub(crate) fn trim_on_route_leave(&mut self, cx: &mut Context<Self>) {
        self.cancel_prefetches();
        self.cancel_detail();
        if self.search.searching {
            self.cancel_search();
            self.search.searching = false;
        }
        self.clear_icon_cache(cx);
        self.clear_memory_caches();
        self.reset_detail_fields();
        self.install.installed_snapshot = Arc::new(InstalledResourcesSnapshot::default());
        cx.notify();
    }
}
