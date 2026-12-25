//! 实例内容与 XMCL 式全局资源库状态实体。

pub(crate) mod actions;
#[allow(dead_code)]
pub(crate) mod maintenance;

use gpui_kit::Context;
use silex_content::modrinth::ResourceUpdateCandidate;
use silex_content::store::{
    GcReport, IndexedBlob, InstanceResourceView, ResourceKind, SyncInstanceReport,
};

/// 内容标签页筛选分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ResourceFilterKind {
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

impl ResourceFilterKind {
    /// 判断指定资源类别是否匹配当前筛选器。
    pub(crate) const fn matches(self, kind: ResourceKind) -> bool {
        match self {
            Self::All => true,
            Self::Mod => matches!(kind, ResourceKind::Mod),
            Self::ResourcePack => matches!(kind, ResourceKind::ResourcePack),
            Self::ShaderPack => matches!(kind, ResourceKind::ShaderPack),
        }
    }
}

/// 实例资源与全局 CAS 资源库状态实体。
#[allow(dead_code)]
pub(crate) struct ResourcesStoreState {
    /// 当前正在查看/同步的实例稳定 ID。
    pub(crate) active_instance_id: Option<String>,
    /// 当前实例已纳管的资源视图列表。
    pub(crate) items: Vec<InstanceResourceView>,
    /// 全局资源库搜索结果（供一键复用抽屉展示）。
    pub(crate) global_blobs: Vec<IndexedBlob>,
    /// 当前实例检测到可更新的 Modrinth 资源候选。
    pub(crate) updates: Vec<ResourceUpdateCandidate>,
    /// 内容分类筛选。
    pub(crate) filter: ResourceFilterKind,
    /// 内容关键词搜索。
    pub(crate) search_query: String,
    /// 是否正在同步与自动纳管。
    pub(crate) syncing: bool,
    /// 是否正在检查 Modrinth 更新。
    pub(crate) checking_updates: bool,
    /// 是否正在执行批量写时复制更新。
    pub(crate) updating: bool,
    /// 是否正在执行孤儿资源垃圾回收。
    pub(crate) gc_running: bool,
    /// 最近一次自动纳管报告。
    pub(crate) last_sync_report: Option<SyncInstanceReport>,
    /// 最近一次垃圾回收报告。
    pub(crate) last_gc_report: Option<GcReport>,
    /// 最近一次错误信息。
    pub(crate) last_error: Option<String>,
}

#[allow(dead_code)]
impl ResourcesStoreState {
    /// 构造默认资源库状态。
    pub(crate) fn new() -> Self {
        Self {
            active_instance_id: None,
            items: Vec::new(),
            global_blobs: Vec::new(),
            updates: Vec::new(),
            filter: ResourceFilterKind::All,
            search_query: String::new(),
            syncing: false,
            checking_updates: false,
            updating: false,
            gc_running: false,
            last_sync_report: None,
            last_gc_report: None,
            last_error: None,
        }
    }

    /// 返回按分类与关键词过滤后的实例资源视图列表。
    pub(crate) fn filtered_items(&self) -> Vec<&InstanceResourceView> {
        let kw = self.search_query.trim().to_ascii_lowercase();
        self.items
            .iter()
            .filter(|view| {
                if !self.filter.matches(view.reference.kind) {
                    return false;
                }
                if kw.is_empty() {
                    return true;
                }
                let path_hit = view
                    .reference
                    .relative_path
                    .to_ascii_lowercase()
                    .contains(&kw);
                let meta_hit = view.blob.as_ref().is_some_and(|blob| {
                    blob.metadata.name.to_ascii_lowercase().contains(&kw)
                        || blob
                            .metadata
                            .id
                            .as_deref()
                            .is_some_and(|id| id.to_ascii_lowercase().contains(&kw))
                        || blob
                            .metadata
                            .authors
                            .iter()
                            .any(|a| a.to_ascii_lowercase().contains(&kw))
                });
                path_hit || meta_hit
            })
            .collect()
    }

    /// 切换内容分类筛选。
    pub(crate) fn set_filter(&mut self, filter: ResourceFilterKind, cx: &mut Context<Self>) {
        if self.filter != filter {
            self.filter = filter;
            cx.notify();
        }
    }

    /// 更新内容关键词搜索。
    pub(crate) fn set_search(&mut self, query: impl Into<String>, cx: &mut Context<Self>) {
        let next = query.into();
        if self.search_query != next {
            self.search_query = next;
            cx.notify();
        }
    }
}
