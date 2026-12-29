//! Modrinth 社区状态实体的 L1 图标缓存读取、清空与批次取消令牌管理。

use gpui_kit::App;
use tokio_util::sync::CancellationToken;

use crate::features::community::core::icons::CachedIcon;
use crate::features::community::core::store::CommunityStoreState;

impl CommunityStoreState {
    /// 从 L1 LRU 缓存读取已就绪的项目图标。
    pub(in crate::features::community) fn cached_icon(&self, url: &str) -> Option<CachedIcon> {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return None;
        }
        self.icons.lru.get(trimmed)
    }

    /// 清空 L1 内存图标缓存、释放全部已登记 GPUI 图片资产、清理失败退避记录并取消在途图标拉取。
    pub(crate) fn clear_icon_cache(&mut self, cx: &mut App) {
        if let Some(prev) = self.icons.batch_cancel.take() {
            prev.cancel();
        }
        if let Some(prev) = self.icons.detail_cancel.take() {
            prev.cancel();
        }
        self.icons.lru.clear_with_cx(cx);
        self.icons.in_flight.clear();
        self.icons.failed_until.clear();
        self.icons.cache_epoch = self.icons.cache_epoch.wrapping_add(1);
    }

    /// 取消前一批次搜索图标预取并生成新的批次取消令牌。
    pub(in crate::features::community) fn reset_search_icon_batch(&mut self) -> CancellationToken {
        if let Some(prev) = self.icons.batch_cancel.take() {
            prev.cancel();
        }
        let next = CancellationToken::new();
        self.icons.batch_cancel = Some(next.clone());
        next
    }

    /// 取消前一批次详情页图标预取并生成新的批次取消令牌。
    pub(in crate::features::community) fn reset_detail_icon_batch(&mut self) -> CancellationToken {
        if let Some(prev) = self.icons.detail_cancel.take() {
            prev.cancel();
        }
        let next = CancellationToken::new();
        self.icons.detail_cancel = Some(next.clone());
        next
    }
}
