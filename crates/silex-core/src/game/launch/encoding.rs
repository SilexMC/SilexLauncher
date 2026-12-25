//! 游戏子进程日志流字节解码器（UTF-8 优先 + GB18030/GBK 安全回退）。
//!
//! Windows 中文环境下 JVM 与原生库可能输出 GBK/GB18030 编码的日志字节流，
//! 本模块按行执行无损 UTF-8 优先解码，并在遇到非 UTF-8 字节时安全回退至 GB18030，
//! 保证解码过程永不 panic。

/// 将单行原始日志字节流解码为 UTF-8 字符串，并剥离行尾的 `\r` 与 `\n`。
///
/// 解码策略：
/// 1. 剥离末尾所有 `\r` 与 `\n` 字节；
/// 2. 优先尝试零拷贝 UTF-8 校验解码；
/// 3. 若包含非 UTF-8 字节，则安全回退至 `GB18030`（完全超集兼容 GBK/GB2312）解码。
#[must_use]
pub fn decode_log_line(bytes: &[u8]) -> String {
    let trimmed = strip_trailing_line_breaks(bytes);
    if let Ok(utf8) = std::str::from_utf8(trimmed) {
        return utf8.to_owned();
    }
    let (decoded, _, _) = encoding_rs::GB18030.decode(trimmed);
    decoded.into_owned()
}

/// 剥离字节切片末尾的 `\r` 与 `\n` 换行符。
fn strip_trailing_line_breaks(mut bytes: &[u8]) -> &[u8] {
    while let Some(&last) = bytes.last() {
        if last == b'\n' || last == b'\r' {
            bytes = &bytes[..bytes.len() - 1];
        } else {
            break;
        }
    }
    bytes
}
