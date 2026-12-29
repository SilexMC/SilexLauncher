//! 流式文件摘要计算（SHA-1 / SHA-256）与本地完整性校验。

use std::fmt::Write as _;
use std::io::ErrorKind;
use std::path::Path;

use sha1::Digest as _;
use sha1::Sha1;
use sha2::Sha256;
use tokio::io::AsyncReadExt as _;

use crate::error::{CoreError, Result};

/// 流式读盘计算摘要时的缓冲区大小（64 KiB）。
const HASH_READ_BUFFER_SIZE: usize = 64 * 1024;

/// 支持的文件完整性校验摘要算法。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HashAlgorithm {
    /// SHA-1（Minecraft 版本元数据、本体、依赖库与资源对象标准校验算法）。
    Sha1,
    /// SHA-256（`authlib-injector` 等扩展组件校验算法）。
    Sha256,
}

/// 预期的文件完整性摘要（算法 + 小写十六进制字符串）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedHash {
    /// 摘要算法。
    pub algorithm: HashAlgorithm,
    /// 规范化后的小写十六进制摘要。
    pub hex: String,
}

impl ExpectedHash {
    /// 构造指定算法的预期摘要，自动裁剪空白并规范化为小写十六进制。
    pub fn new(algorithm: HashAlgorithm, hex: impl Into<String>) -> Self {
        let normalized = hex.into().trim().to_ascii_lowercase();
        Self {
            algorithm,
            hex: normalized,
        }
    }

    /// 构造 SHA-1 预期摘要。
    pub fn sha1(hex: impl Into<String>) -> Self {
        Self::new(HashAlgorithm::Sha1, hex)
    }

    /// 构造 SHA-256 预期摘要。
    pub fn sha256(hex: impl Into<String>) -> Self {
        Self::new(HashAlgorithm::Sha256, hex)
    }

    /// 忽略大小写比较实际摘要是否与预期一致。
    pub fn matches(&self, actual_hex: &str) -> bool {
        self.hex.eq_ignore_ascii_case(actual_hex.trim())
    }
}

/// 流式摘要计算器，可在网络下载写盘时同步增量更新。
pub(crate) enum StreamingHasher {
    /// SHA-1 流式状态机。
    Sha1(Sha1),
    /// SHA-256 流式状态机。
    Sha256(Sha256),
}

impl StreamingHasher {
    /// 创建指定算法的流式摘要计算器。
    pub(crate) fn new(algorithm: HashAlgorithm) -> Self {
        match algorithm {
            HashAlgorithm::Sha1 => Self::Sha1(Sha1::new()),
            HashAlgorithm::Sha256 => Self::Sha256(Sha256::new()),
        }
    }

    /// 增量写入字节分片。
    pub(crate) fn update(&mut self, data: &[u8]) {
        match self {
            Self::Sha1(hasher) => hasher.update(data),
            Self::Sha256(hasher) => hasher.update(data),
        }
    }

    /// 结束计算并返回小写十六进制摘要字符串。
    pub(crate) fn finalize_hex(self) -> String {
        match self {
            Self::Sha1(hasher) => encode_lower_hex(&hasher.finalize()),
            Self::Sha256(hasher) => encode_lower_hex(&hasher.finalize()),
        }
    }
}

/// 计算内存字节切片的小写十六进制摘要。
pub fn hash_bytes(algorithm: HashAlgorithm, data: &[u8]) -> String {
    let mut hasher = StreamingHasher::new(algorithm);
    hasher.update(data);
    hasher.finalize_hex()
}

/// 异步流式计算本地文件的小写十六进制摘要。
pub async fn hash_file(path: &Path, algorithm: HashAlgorithm) -> Result<String> {
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|source| io_err(path, source))?;
    let mut hasher = StreamingHasher::new(algorithm);
    let mut buffer = vec![0u8; HASH_READ_BUFFER_SIZE];

    loop {
        let read = file
            .read(&mut buffer)
            .await
            .map_err(|source| io_err(path, source))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }

    Ok(hasher.finalize_hex())
}

/// 校验本地文件是否已存在且满足预期的大小与摘要。
///
/// 若 `expected_size` 与 `expected_hash` 均为 `None`，由于无法确认文件完整性，
/// 本函数返回 `Ok(false)` 以促使调用方重新下载。
pub async fn verify_file(
    path: &Path,
    expected_size: Option<u64>,
    expected_hash: Option<&ExpectedHash>,
) -> Result<bool> {
    if expected_size.is_none() && expected_hash.is_none() {
        return Ok(false);
    }

    let metadata = match tokio::fs::metadata(path).await {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(false),
        Err(source) => return Err(io_err(path, source)),
    };

    if !metadata.is_file() {
        return Ok(false);
    }

    if let Some(size) = expected_size
        && metadata.len() != size
    {
        return Ok(false);
    }

    if let Some(expected) = expected_hash {
        let actual = hash_file(path, expected.algorithm).await?;
        if !expected.matches(&actual) {
            return Ok(false);
        }
    }

    Ok(true)
}

/// 将字节切片编码为小写十六进制字符串。
fn encode_lower_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

/// 包装路径相关的标准 I/O 错误。
fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}
