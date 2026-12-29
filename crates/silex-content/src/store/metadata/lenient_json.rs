//! 宽容 JSON 清洗器（BOM / 注释 / 裸控制字符 / 尾随逗号）与 Minecraft 文本组件提取。

use serde_json::Value as JsonValue;

/// 提取 `pack.mcmeta` 的 `description`（兼容字符串、文本组件对象与组件数组）。
pub(super) fn extract_mc_text_component(value: &JsonValue) -> Option<String> {
    match value {
        JsonValue::String(s) => {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        JsonValue::Object(map) => json_non_empty_str(map.get("text")),
        JsonValue::Array(items) => {
            let joined: String = items
                .iter()
                .filter_map(extract_mc_text_component)
                .collect::<Vec<_>>()
                .join("");
            let trimmed = joined.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        _ => None,
    }
}

/// 读取非空 JSON 字符串并裁剪首尾空白。
pub(super) fn json_non_empty_str(value: Option<&JsonValue>) -> Option<String> {
    let text = value?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// 剥离文本开头可能存在的 UTF-8 BOM。
pub(super) fn strip_bom(raw: &str) -> &str {
    raw.strip_prefix('\u{feff}').unwrap_or(raw)
}

/// 宽松 JSON 解析器：优先走标准 `serde_json` 快路径，失败时自动修复
/// Minecraft 模组/资源包元数据中常见的未转义字符串控制字符（如裸换行符）、
/// 单行/块注释与尾随逗号后再解析。
pub(super) fn parse_lenient_json(raw: &str) -> Option<JsonValue> {
    let trimmed = strip_bom(raw);
    if let Ok(value) = serde_json::from_str::<JsonValue>(trimmed) {
        return Some(value);
    }
    let sanitized = strip_trailing_commas(&sanitize_json_strings_and_comments(trimmed));
    serde_json::from_str::<JsonValue>(&sanitized).ok()
}

/// 转义 JSON 字符串字面量内部的裸控制字符，并移除字符串外的 `//` 与 `/* */` 注释。
fn sanitize_json_strings_and_comments(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    let mut in_string = false;
    let mut escape = false;

    while let Some(ch) = chars.next() {
        if in_string {
            if escape {
                out.push(ch);
                escape = false;
            } else if ch == '\\' {
                out.push(ch);
                escape = true;
            } else if ch == '"' {
                out.push(ch);
                in_string = false;
            } else if ch == '\n' {
                out.push_str("\\n");
            } else if ch == '\r' {
                out.push_str("\\r");
            } else if ch == '\t' {
                out.push_str("\\t");
            } else if (ch as u32) < 0x20 {
                let code = ch as u32;
                out.push_str(&format!("\\u{code:04x}"));
            } else {
                out.push(ch);
            }
        } else if ch == '"' {
            out.push(ch);
            in_string = true;
        } else if ch == '/' && chars.peek() == Some(&'/') {
            chars.next();
            for next_ch in chars.by_ref() {
                if next_ch == '\n' {
                    out.push('\n');
                    break;
                }
            }
        } else if ch == '/' && chars.peek() == Some(&'*') {
            chars.next();
            while let Some(next_ch) = chars.next() {
                if next_ch == '*' && chars.peek() == Some(&'/') {
                    chars.next();
                    break;
                }
            }
        } else {
            out.push(ch);
        }
    }

    out
}

/// 移除 JSON 对象与数组末尾的多余尾随逗号（仅处理字符串字面量之外的逗号）。
fn strip_trailing_commas(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut in_string = false;
    let mut escape = false;

    let mut i = 0;
    while i < bytes.len() {
        let ch = raw[i..].chars().next().unwrap_or('\0');
        let ch_len = ch.len_utf8();
        if in_string {
            out.push(ch);
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_string = false;
            }
        } else if ch == '"' {
            out.push(ch);
            in_string = true;
        } else if ch == ',' {
            let next_non_ws = raw[i + ch_len..].chars().find(|c| !c.is_whitespace());
            if !matches!(next_non_ws, Some('}' | ']')) {
                out.push(ch);
            }
        } else {
            out.push(ch);
        }
        i += ch_len;
    }

    out
}
