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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_utf8_chinese_and_strips_crlf() {
        let input = "启动 Minecraft 成功：加载世界完成\r\n".as_bytes();
        assert_eq!(decode_log_line(input), "启动 Minecraft 成功：加载世界完成");
    }

    #[test]
    fn decodes_gbk_chinese_bytes_without_mojibake() {
        let expected = "错误：无法分配足够的内存空间";
        let (encoded, _, had_errors) = encoding_rs::GBK.encode(expected);
        assert!(!had_errors);

        let mut bytes = encoded.into_owned();
        bytes.extend_from_slice(b"\r\n");

        assert_eq!(decode_log_line(&bytes), expected);
    }

    #[test]
    fn handles_mixed_invalid_bytes_safely_and_strips_newlines() {
        // 混合非法字节与有效 ASCII，确保回退解码永不 panic 且剥离结尾换行
        let raw: &[u8] = &[b'O', b'K', b' ', 0xFF, 0xFE, b' ', b'!', b'\r', b'\n'];
        let decoded = decode_log_line(raw);
        assert!(decoded.starts_with("OK "));
        assert!(decoded.ends_with('!'));
        assert!(!decoded.contains('\r'));
        assert!(!decoded.contains('\n'));
    }

    #[test]
    fn handles_empty_and_newline_only_lines() {
        assert_eq!(decode_log_line(b""), "");
        assert_eq!(decode_log_line(b"\n"), "");
        assert_eq!(decode_log_line(b"\r\n"), "");
    }
}
