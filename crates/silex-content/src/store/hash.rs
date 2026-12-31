//! 三合一摘要流式计算（SHA-1 / SHA-256 / SHA-512）与十六进制校验辅助函数。

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use sha1::Digest as _;
use sha1::Sha1;
use sha2::{Sha256, Sha512};

use crate::error::{ContentError, Result};
use crate::store::model::BlobHashes;

/// 流式读写与哈希计算缓冲区大小（64 KiB）。
const STREAM_BUFFER_SIZE: usize = 64 * 1024;

/// 单遍流式计算读取器的 SHA-1 / SHA-256 / SHA-512 摘要与总字节数。
pub(crate) fn compute_hashes_from_reader<R: Read>(reader: &mut R) -> Result<BlobHashes> {
    let mut sha1 = Sha1::new();
    let mut sha256 = Sha256::new();
    let mut sha512 = Sha512::new();
    let mut buffer = vec![0u8; STREAM_BUFFER_SIZE];
    let mut size = 0u64;

    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|source| ContentError::io(Path::new("<reader>"), source))?;
        if read == 0 {
            break;
        }
        let chunk = &buffer[..read];
        sha1.update(chunk);
        sha256.update(chunk);
        sha512.update(chunk);
        size += read as u64;
    }

    Ok(BlobHashes {
        sha1: encode_lower_hex(&sha1.finalize()),
        sha256: encode_lower_hex(&sha256.finalize()),
        sha512: encode_lower_hex(&sha512.finalize()),
        size,
    })
}

/// 计算内存字节切片的三合一摘要。
#[cfg(test)]
pub(crate) fn compute_hashes_from_bytes(data: &[u8]) -> BlobHashes {
    let sha1 = encode_lower_hex(&Sha1::digest(data));
    let sha256 = encode_lower_hex(&Sha256::digest(data));
    let sha512 = encode_lower_hex(&Sha512::digest(data));
    BlobHashes {
        sha1,
        sha256,
        sha512,
        size: data.len() as u64,
    }
}

/// 单遍流式计算本地文件的三合一摘要。
pub(crate) fn compute_hashes_from_file(path: &Path) -> Result<BlobHashes> {
    let mut file = File::open(path).map_err(|source| ContentError::io(path, source))?;
    compute_hashes_from_reader(&mut file).map_err(|err| match err {
        ContentError::Io { source, .. } => ContentError::io(path, source),
        other => other,
    })
}

/// 将字节流写入临时文件并同步计算三合一摘要，写完后执行 `sync_all`。
pub(super) fn stream_to_temp_and_hash<R: Read>(
    reader: &mut R,
    temp_path: &Path,
) -> Result<BlobHashes> {
    let mut out = File::create(temp_path).map_err(|source| ContentError::io(temp_path, source))?;
    let mut sha1 = Sha1::new();
    let mut sha256 = Sha256::new();
    let mut sha512 = Sha512::new();
    let mut buffer = vec![0u8; STREAM_BUFFER_SIZE];
    let mut size = 0u64;

    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|source| ContentError::io(temp_path, source))?;
        if read == 0 {
            break;
        }
        let chunk = &buffer[..read];
        out.write_all(chunk)
            .map_err(|source| ContentError::io(temp_path, source))?;
        sha1.update(chunk);
        sha256.update(chunk);
        sha512.update(chunk);
        size += read as u64;
    }

    out.flush()
        .map_err(|source| ContentError::io(temp_path, source))?;
    out.sync_all()
        .map_err(|source| ContentError::io(temp_path, source))?;

    Ok(BlobHashes {
        sha1: encode_lower_hex(&sha1.finalize()),
        sha256: encode_lower_hex(&sha256.finalize()),
        sha512: encode_lower_hex(&sha512.finalize()),
        size,
    })
}

/// 校验并规范化 64 位小写十六进制 SHA-256 字符串。
pub(super) fn normalize_sha256(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if !is_hex_len(trimmed, 64) {
        return Err(ContentError::InvalidHash {
            algorithm: "sha256",
            value: trimmed.to_owned(),
        });
    }
    Ok(trimmed.to_ascii_lowercase())
}

/// 判断字符串是否恰好为指定长度的纯 ASCII 十六进制字符。
pub(super) fn is_hex_len(value: &str, expected_len: usize) -> bool {
    value.len() == expected_len && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 将摘要字节切片编码为小写十六进制字符串。
fn encode_lower_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}
