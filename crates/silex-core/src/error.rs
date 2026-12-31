//! `silex-core` 强类型错误定义。
//!
//! 核心层不直接生成面向终端用户的多语言文案，由上层 `silex-app` 根据错误变体与字段完成本地化渲染。
//!
//! ## 分层归属约定
//! - **身份与凭据层**：[`CoreError::Auth`]、[`CoreError::KeyringUnavailable`]、[`CoreError::Vault`]（含 [`VaultErrorKind`]）
//! - **配置与输入校验层**：[`CoreError::InvalidConfig`]（用户配置、代理 URL、安全 ID、实例参数与内存边界）、
//!   [`CoreError::InvalidJavaPath`]、[`CoreError::DirectoriesUnavailable`]
//! - **游戏元数据与归档层**：[`CoreError::InvalidMetadata`]（版本清单、版本 JSON、Maven 坐标、安装器归档、
//!   Processor `Main-Class` / 输出路径边界校验）
//! - **网络与完整性校验层**：[`CoreError::Mirror`]、[`CoreError::HashMismatch`]、[`CoreError::DownloadFailed`]
//! - **运行时与执行层**：[`CoreError::NoCompatibleJava`]、[`CoreError::JavaVersionMismatch`]、
//!   [`CoreError::ProcessorFailed`]、[`CoreError::Io`]、[`CoreError::Cancelled`]

use std::fmt;
use std::path::PathBuf;

use thiserror::Error;

/// 核心引擎统一结果类型。
pub type Result<T> = std::result::Result<T, CoreError>;

/// 凭据库（Vault）操作失败的强类型分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultErrorKind {
    /// 读取凭据失败或所需令牌缺失。
    Read,
    /// 写入凭据失败。
    Write,
    /// 删除凭据失败。
    Delete,
    /// 凭据分片元数据或负载损坏、编码非法或分片缺失。
    Corrupted,
}

impl fmt::Display for VaultErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Delete => "delete",
            Self::Corrupted => "corrupted",
        };
        f.write_str(label)
    }
}

/// `silex-core` 分层强类型错误。
#[derive(Debug, Error)]
pub enum CoreError {
    /// 认证协议层错误（来自 `mc-authkit`）。
    #[error("authentication error: {0}")]
    Auth(#[from] mc_authkit::AuthError),

    /// 系统凭据管理器（OS Keyring）不可用，拒绝明文落盘。
    #[error("os keyring unavailable: {detail}")]
    KeyringUnavailable {
        /// 底层错误诊断摘要（已避免包含敏感令牌）。
        detail: String,
    },

    /// 凭据库读写失败。
    #[error("credential vault {kind} failed: {detail}")]
    Vault {
        /// 失败的操作或故障类别。
        kind: VaultErrorKind,
        /// 操作失败说明。
        detail: String,
    },

    /// 用户指定的自定义 Java 可执行文件路径无效或无法读取版本信息。
    #[error("invalid java executable path: {path}")]
    InvalidJavaPath {
        /// 无效的 Java 可执行文件路径。
        path: PathBuf,
    },

    /// 配置或 URL 格式非法。
    #[error("invalid configuration: {detail}")]
    InvalidConfig {
        /// 非法配置说明。
        detail: String,
    },

    /// Minecraft 元数据（清单、版本 JSON、依赖坐标或资源索引）解析失败。
    #[error("invalid minecraft metadata: {detail}")]
    InvalidMetadata {
        /// 解析失败说明。
        detail: String,
    },

    /// 无法定位当前平台的标准应用目录。
    #[error("failed to resolve standard application directories")]
    DirectoriesUnavailable,

    /// 目标路径或文件读写 I/O 错误。
    #[error("io error at {path}: {source}")]
    Io {
        /// 发生错误的路径。
        path: PathBuf,
        /// 底层 I/O 错误。
        #[source]
        source: std::io::Error,
    },

    /// 系统中未检测到任何可用的兼容 Java 运行时。
    #[error("no compatible java runtime found: required java {required}")]
    NoCompatibleJava {
        /// 目标 Minecraft 版本要求的 Java 主版本号。
        required: u32,
    },

    /// 检测到 Java 主版本不满足目标 Minecraft 版本要求（Java 8 需精确匹配，现代版本需满足最低主版本）。
    #[error("java major version mismatch: required {required}, found {found}")]
    JavaVersionMismatch {
        /// 目标 Minecraft 版本要求的 Java 主版本号（Java 8 需精确匹配，现代版本为最低主版本）。
        required: u32,
        /// 当前选定 Java 的主版本号。
        found: u32,
    },

    /// 下载或网络镜像源请求失败。
    #[error("mirror request failed for {url}: {detail}")]
    Mirror {
        /// 请求目标地址。
        url: String,
        /// 失败原因。
        detail: String,
    },

    /// 文件摘要校验不匹配。
    #[error("checksum mismatch for {path}: expected {expected}, actual {actual}")]
    HashMismatch {
        /// 发生校验失败的目标路径。
        path: PathBuf,
        /// 预期小写十六进制摘要。
        expected: String,
        /// 实际计算出的小写十六进制摘要。
        actual: String,
    },

    /// 文件下载在耗尽候选源与重试后仍失败。
    #[error("download failed for {url} (target {path}): {detail}")]
    DownloadFailed {
        /// 原始或最后尝试的下载地址。
        url: String,
        /// 目标落盘路径。
        path: PathBuf,
        /// 失败诊断摘要。
        detail: String,
    },

    /// Mod Loader 安装后处理器（Java Processor）执行失败。
    #[error("loader processor '{jar}' failed (exit code {exit_code:?}): {detail}")]
    ProcessorFailed {
        /// 执行失败的 Processor Maven 坐标。
        jar: String,
        /// 子进程退出码。
        exit_code: Option<i32>,
        /// 已脱敏的错误输出摘要。
        detail: String,
    },

    /// 皮肤纹理校验或离线快照渲染失败。
    #[error("skin error: {0}")]
    Skin(#[from] silex_skin::SkinError),

    /// 当前认证服务器不支持通过启动器直接上传皮肤（例如未开放 Yggdrasil `uploadableTextures` 接口）。
    #[error("skin upload is not supported by authentication server: {server}")]
    SkinUploadUnsupported {
        /// 认证服务器根地址或标识。
        server: String,
    },

    /// 异步操作被主动取消。
    #[error("operation cancelled")]
    Cancelled,
}

impl CoreError {
    /// 构造路径关联的 I/O 错误。
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    /// 将异步阻塞任务 Join 失败包装为路径关联的 I/O 错误。
    pub fn join_io(path: impl Into<PathBuf>, err: &tokio::task::JoinError) -> Self {
        Self::io(
            path,
            std::io::Error::other(format!("blocking task failed: {err}")),
        )
    }
}
