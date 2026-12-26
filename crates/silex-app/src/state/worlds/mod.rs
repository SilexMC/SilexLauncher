//! 单人世界存档 NBT 元数据状态实体。

pub(crate) mod actions;
pub(crate) mod helpers;

use silex_core::instance::WorldSummary;

/// 单人世界存档状态实体。
pub(crate) struct WorldsStoreState {
    /// 当前正在展示存档的实例稳定 ID。
    pub(crate) active_instance_id: Option<String>,
    /// 已解析并排序的世界存档列表。
    pub(crate) worlds: Vec<WorldSummary>,
    /// 因缺失或损坏 `level.dat` 而被容错跳过的目录数。
    pub(crate) skipped_count: usize,
    /// 是否正在扫描存档目录。
    pub(crate) loading: bool,
    /// 最近一次扫描错误信息。
    pub(crate) last_error: Option<String>,
}

impl WorldsStoreState {
    /// 构造默认世界存档状态。
    pub(crate) fn new() -> Self {
        Self {
            active_instance_id: None,
            worlds: Vec::new(),
            skipped_count: 0,
            loading: false,
            last_error: None,
        }
    }
}
