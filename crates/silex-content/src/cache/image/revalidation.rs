//! [`ImageCache`] 单飞去重守卫与 HTTP 条件复检（`If-None-Match`）辅助类型。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tokio::sync::broadcast;

use crate::cache::image::{InFlightMap, InFlightPayload};
use crate::cache::types::ImageCacheRecord;

/// 本地可用于 `If-None-Match` 条件复检的存量缓存记录。
pub(super) struct LocalRevalidation {
    pub(super) record: ImageCacheRecord,
    pub(super) local_path: PathBuf,
    pub(super) etag: String,
}

/// 候选 URL 下载阶段的结果。
pub(super) enum CandidateDownloadOutcome {
    /// 服务端返回 `304 Not Modified`，可直接复用本地磁盘文件。
    NotModified { etag: Option<String> },
    /// 服务端返回 `2xx` 新内容。
    Downloaded {
        raw_bytes: Vec<u8>,
        etag: Option<String>,
    },
}

/// 单飞映射表 RAII 清理守卫。
pub(super) struct InFlightGuard {
    map: Arc<Mutex<InFlightMap>>,
    key: String,
    active: bool,
}

impl InFlightGuard {
    /// 创建并激活指定 `key` 的单飞清理守卫。
    pub(super) fn new(map: Arc<Mutex<InFlightMap>>, key: String) -> Self {
        Self {
            map,
            key,
            active: true,
        }
    }

    /// 返回当前单飞条目的键值借用。
    pub(super) fn key(&self) -> &str {
        &self.key
    }

    /// 从单飞映射表中移除并返回当前发送端，确保后续请求不会订阅已完成通道。
    pub(super) fn take_sender(
        &mut self,
    ) -> Option<broadcast::Sender<std::result::Result<InFlightPayload, String>>> {
        if !self.active {
            return None;
        }
        self.active = false;
        self.map
            .lock()
            .ok()
            .and_then(|mut guard| guard.remove(&self.key))
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = self.take_sender();
        }
    }
}
