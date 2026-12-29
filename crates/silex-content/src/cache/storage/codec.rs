//! 元数据载荷自适应透明压缩与安全解码（基于工作区已有的 `flate2` Raw Deflate）。

use std::io::{Read as _, Write as _};

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use rusqlite::types::ValueRef;

/// 载荷编码：明文 UTF-8 `TEXT`。
pub(crate) const ENCODING_PLAIN_UTF8: i64 = 0;

/// 载荷编码：Raw Deflate 压缩 `BLOB`。
pub(crate) const ENCODING_RAW_DEFLATE: i64 = 1;

/// 触发 Raw Deflate 压缩的最小原始载荷字节阈值。
pub(crate) const COMPRESSION_MIN_BYTES: usize = 1024;

/// 编码后的元数据载荷及其 SQLite 绑定形式。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EncodedPayload<'a> {
    /// 明文 UTF-8 文本（`encoding = 0`）。
    Plain(&'a str),
    /// Raw Deflate 压缩字节（`encoding = 1`）。
    Deflate(Vec<u8>),
}

impl<'a> EncodedPayload<'a> {
    /// 返回写入 `metadata_cache.encoding` 列的编码枚举值。
    pub(crate) fn encoding(&self) -> i64 {
        match self {
            Self::Plain(_) => ENCODING_PLAIN_UTF8,
            Self::Deflate(_) => ENCODING_RAW_DEFLATE,
        }
    }

    /// 返回实际落盘载荷的字节数（写入 `size_bytes` 列）。
    pub(crate) fn stored_size_bytes(&self) -> usize {
        match self {
            Self::Plain(text) => text.len(),
            Self::Deflate(bytes) => bytes.len(),
        }
    }
    /// 返回可直接绑定到 SQLite 参数的 [`ValueRef`]（明文为 `Text`，压缩为 `Blob`）。
    pub(crate) fn as_sql_value(&self) -> ValueRef<'_> {
        match self {
            Self::Plain(text) => ValueRef::Text(text.as_bytes()),
            Self::Deflate(bytes) => ValueRef::Blob(bytes.as_slice()),
        }
    }
}

/// 按自适应阈值对 UTF-8 元数据载荷执行编码：
/// - `payload.len() < 1024`：保持明文 UTF-8（`encoding = 0`）；
/// - `payload.len() >= 1024`：使用 `Compression::fast()` 执行 Raw Deflate 压缩，
///   仅当压缩后体积 `<= payload.len() * 9 / 10` 时返回压缩 `BLOB`（`encoding = 1`），
///   否则回退明文 UTF-8（`encoding = 0`）。
pub(crate) fn encode_payload(payload: &str) -> EncodedPayload<'_> {
    if payload.len() < COMPRESSION_MIN_BYTES {
        return EncodedPayload::Plain(payload);
    }

    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
    if encoder.write_all(payload.as_bytes()).is_err() {
        return EncodedPayload::Plain(payload);
    }
    let Ok(compressed) = encoder.finish() else {
        return EncodedPayload::Plain(payload);
    };

    if compressed.len() <= payload.len() * 9 / 10 {
        EncodedPayload::Deflate(compressed)
    } else {
        EncodedPayload::Plain(payload)
    }
}

/// 按 `encoding` 与 SQLite 列原始值 [`ValueRef`] 安全解码载荷为 UTF-8 字符串。
///
/// 严禁对压缩 `BLOB` 直接调用 `row.get::<_, String>`；任何类型不匹配、解压失败或 UTF-8 校验失败
/// 均返回 `Err`，供读路径触发损坏行自愈删除。
pub(crate) fn decode_payload(
    value: ValueRef<'_>,
    encoding: i64,
) -> std::result::Result<String, &'static str> {
    match encoding {
        ENCODING_PLAIN_UTF8 => match value {
            ValueRef::Text(bytes) | ValueRef::Blob(bytes) => std::str::from_utf8(bytes)
                .map(str::to_owned)
                .map_err(|_| "invalid utf-8 in plain metadata payload"),
            _ => Err("unexpected sqlite value type for plain metadata payload"),
        },
        ENCODING_RAW_DEFLATE => match value {
            ValueRef::Blob(bytes) => {
                let mut decoder = DeflateDecoder::new(bytes);
                let mut decompressed = Vec::new();
                decoder
                    .read_to_end(&mut decompressed)
                    .map_err(|_| "raw deflate decompression failed")?;
                String::from_utf8(decompressed)
                    .map_err(|_| "invalid utf-8 in decompressed metadata payload")
            }
            _ => Err("expected sqlite blob for deflate metadata payload"),
        },
        _ => Err("unknown metadata payload encoding"),
    }
}
