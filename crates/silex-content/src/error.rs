//! `silex-content` 强类型错误定义。

use std::path::PathBuf;

use silex_core::CoreError;
use thiserror::Error;

/// `silex-content` 统一结果别名。
pub type Result<T> = std::result::Result<T, ContentError>;

/// 内容生态引擎顶层错误枚举（严禁硬编码面向终端用户的自然语言文案）。
#[derive(Debug, Error)]
pub enum ContentError {
    /// 透传来自 `silex-core` 核心引擎的错误。
    #[error(transparent)]
    Core(#[from] CoreError),

    /// 文件系统 I/O 错误。
    #[error("content i/o error at {path}: {source}")]
    Io {
        /// 触发错误的文件或目录路径。
        path: PathBuf,
        /// 底层系统 I/O 错误。
        #[source]
        source: std::io::Error,
    },

    /// 非法的内容摘要格式（例如长度不符或包含非十六进制字符）。
    #[error("invalid content hash ({algorithm}): {value}")]
    InvalidHash {
        /// 摘要算法名称。
        algorithm: &'static str,
        /// 非法摘要值。
        value: String,
    },

    /// 资源索引数据库（SQLite）操作失败。
    #[error("content index database error: {0}")]
    Database(#[from] rusqlite::Error),

    /// 资源索引数据库连接锁不可用（发生中毒）。
    #[error("content index database lock poisoned")]
    DatabaseLock,

    /// 资源元数据解析失败或归档结构非法。
    #[error("invalid content metadata: {detail}")]
    InvalidMetadata {
        /// 结构化诊断摘要。
        detail: String,
    },

    /// 社区资源依赖解析失败（如存在循环依赖或缺失必需版本）。
    #[error("dependency resolution failed: {detail}")]
    DependencyResolution {
        /// 失败原因摘要。
        detail: String,
    },

    /// Modrinth API 请求、限流或响应解析失败。
    #[error("modrinth api error (status={status:?}) at {url}: {detail}")]
    ModrinthApi {
        /// 可选的 HTTP 状态码。
        status: Option<u16>,
        /// 触发错误的请求地址。
        url: String,
        /// 结构化错误摘要。
        detail: String,
    },

    /// `.mrpack` 整合包格式非法、路径越界或超出解压限制。
    #[error("modpack error: {detail}")]
    Modpack {
        /// 失败原因摘要。
        detail: String,
    },

    /// 远程元数据或图标缓存操作失败（如图片解码、转码或拉取失败）。
    #[error("remote cache error: {detail}")]
    Cache {
        /// 失败原因摘要。
        detail: String,
    },

    /// 实例快照创建或回滚失败（如快照不存在或依赖的 CAS blob 缺失）。
    #[error("instance snapshot rollback failed: {detail}")]
    SnapshotRollback {
        /// 失败原因摘要。
        detail: String,
    },
}

impl ContentError {
    /// 构造路径关联的 I/O 错误。
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    /// 判断当前错误是否由外部取消令牌触发。
    pub fn is_cancelled(&self) -> bool {
        matches!(self, Self::Core(CoreError::Cancelled))
    }
}
