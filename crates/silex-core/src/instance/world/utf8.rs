//! 标准 UTF-8 与 Java Modified UTF-8（兼容 `0xC0 0x80` 与 CESU-8 代理对）安全解码器。

/// 判断字节是否为 UTF-8 续字节（`0x80..=0xBF`）。
#[inline]
fn is_cont(byte: u8) -> bool {
    (byte & 0xC0) == 0x80
}

/// 解码标准 UTF-8、4 字节增补平面字符或 Java Modified UTF-8 字节流。
///
/// 非法超长编码（除 `0xC0 0x80` 外）、孤立代理项与超出 `U+10FFFF` 的码点都会安全降级为
/// [`char::REPLACEMENT_CHARACTER`]，绝不 panic 或解码出伪 ASCII。
pub(super) fn decode_modified_utf8(bytes: &[u8]) -> String {
    if let Ok(valid) = std::str::from_utf8(bytes) {
        return valid.to_owned();
    }

    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b0 = bytes[i];
        if b0 < 0x80 {
            out.push(b0 as char);
            i += 1;
        } else if b0 == 0xC0 && i + 1 < bytes.len() && bytes[i + 1] == 0x80 {
            out.push('\0');
            i += 2;
        } else if (0xC2..=0xDF).contains(&b0) && i + 1 < bytes.len() && is_cont(bytes[i + 1]) {
            let cp = (u32::from(b0 & 0x1F) << 6) | u32::from(bytes[i + 1] & 0x3F);
            out.push(char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER));
            i += 2;
        } else if (0xE0..=0xEF).contains(&b0)
            && i + 2 < bytes.len()
            && is_cont(bytes[i + 1])
            && is_cont(bytes[i + 2])
        {
            let cp = (u32::from(b0 & 0x0F) << 12)
                | (u32::from(bytes[i + 1] & 0x3F) << 6)
                | u32::from(bytes[i + 2] & 0x3F);
            if cp < 0x800 {
                // 非法 3 字节超长编码：仅前进 1 字节，避免吞掉后续合法字节。
                out.push(char::REPLACEMENT_CHARACTER);
                i += 1;
                continue;
            }
            if (0xD800..=0xDBFF).contains(&cp) {
                if i + 5 < bytes.len()
                    && bytes[i + 3] == 0xED
                    && is_cont(bytes[i + 4])
                    && is_cont(bytes[i + 5])
                {
                    let low = (u32::from(bytes[i + 3] & 0x0F) << 12)
                        | (u32::from(bytes[i + 4] & 0x3F) << 6)
                        | u32::from(bytes[i + 5] & 0x3F);
                    if (0xDC00..=0xDFFF).contains(&low) {
                        let combined = 0x10000 + ((cp - 0xD800) << 10) + (low - 0xDC00);
                        out.push(char::from_u32(combined).unwrap_or(char::REPLACEMENT_CHARACTER));
                        i += 6;
                        continue;
                    }
                }
                out.push(char::REPLACEMENT_CHARACTER);
                i += 3;
                continue;
            }
            out.push(char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER));
            i += 3;
        } else if (0xF0..=0xF4).contains(&b0)
            && i + 3 < bytes.len()
            && is_cont(bytes[i + 1])
            && is_cont(bytes[i + 2])
            && is_cont(bytes[i + 3])
        {
            let cp = (u32::from(b0 & 0x07) << 18)
                | (u32::from(bytes[i + 1] & 0x3F) << 12)
                | (u32::from(bytes[i + 2] & 0x3F) << 6)
                | u32::from(bytes[i + 3] & 0x3F);
            if (0x10000..=0x10FFFF).contains(&cp) {
                out.push(char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER));
                i += 4;
            } else {
                // 非法 4 字节超长编码或超出 Unicode 最大码点：前进 1 字节。
                out.push(char::REPLACEMENT_CHARACTER);
                i += 1;
            }
        } else {
            out.push(char::REPLACEMENT_CHARACTER);
            i += 1;
        }
    }
    out
}
