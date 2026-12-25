//! 标准 UTF-8 与 Java Modified UTF-8（兼容 `0xC0 0x80` 与 CESU-8 代理对）安全解码器。

/// 解码标准 UTF-8 或 Java Modified UTF-8 字节流；异常字节降级为替换字符，绝不 panic。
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
        } else if (b0 & 0xE0) == 0xC0 && i + 1 < bytes.len() && (bytes[i + 1] & 0xC0) == 0x80 {
            let cp = u32::from(b0 & 0x1F) << 6 | u32::from(bytes[i + 1] & 0x3F);
            out.push(char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER));
            i += 2;
        } else if (b0 & 0xF0) == 0xE0
            && i + 2 < bytes.len()
            && (bytes[i + 1] & 0xC0) == 0x80
            && (bytes[i + 2] & 0xC0) == 0x80
        {
            let cp = (u32::from(b0 & 0x0F) << 12)
                | (u32::from(bytes[i + 1] & 0x3F) << 6)
                | u32::from(bytes[i + 2] & 0x3F);
            if (0xD800..=0xDBFF).contains(&cp)
                && i + 5 < bytes.len()
                && (bytes[i + 3] & 0xF0) == 0xE0
                && (bytes[i + 4] & 0xC0) == 0x80
                && (bytes[i + 5] & 0xC0) == 0x80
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
            out.push(char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER));
            i += 3;
        } else {
            out.push(char::REPLACEMENT_CHARACTER);
            i += 1;
        }
    }
    out
}
