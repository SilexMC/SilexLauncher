//! 启动日志、命令行回显与诊断导出统一脱敏管线。
//!
//! 同时提供“会话精确敏感串替换”与“模式兜底脱敏”（`--accessToken`、`Bearer`、
//! 常见 JSON 凭据字段与标准三段式 JWT），保障诊断输出绝不泄露登录凭据。

/// 敏感信息替换占位符。
pub const REDACTED_PLACEHOLDER: &str = "[REDACTED]";

/// 兜底脱敏的 JSON 凭据字段名列表。
const JSON_CREDENTIAL_KEYS: [&str; 4] = [
    "accessToken",
    "access_token",
    "refresh_token",
    "clientToken",
];

/// 统一日志与命令脱敏器。
#[derive(Debug, Default, Clone)]
pub struct LogSanitizer {
    /// 已注册的精确敏感串（按长度降序排列，防止短子串先破坏长令牌匹配）。
    secrets: Vec<String>,
}

impl LogSanitizer {
    /// 创建一个空的脱敏器实例。
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册一个需强制脱敏的精确敏感字符串（如 `access_token`、`refresh_token`、`client_token`）。
    ///
    /// 过短（小于 4 字节）的空白或占位值会被忽略，避免误伤正常日志文本。
    pub fn register_secret(&mut self, secret: impl AsRef<str>) {
        let value = secret.as_ref();
        if value.len() < 4 {
            return;
        }
        if !self.secrets.iter().any(|existing| existing == value) {
            self.secrets.push(value.to_owned());
            self.secrets.sort_by_key(|a| std::cmp::Reverse(a.len()));
        }
    }

    /// 对单行或多行文本执行完整脱敏。
    pub fn sanitize(&self, input: &str) -> String {
        let mut output = input.to_owned();

        // 1. 优先精确替换当前会话注册的全部敏感凭据
        for secret in &self.secrets {
            if output.contains(secret.as_str()) {
                output = output.replace(secret.as_str(), REDACTED_PLACEHOLDER);
            }
        }

        // 2. 兜底拦截命令行参数、HTTP 授权头、JSON 凭据字段与 JWT
        output = redact_flag_value(&output, "--accessToken");
        output = redact_bearer_tokens(&output);
        output = redact_json_credential_fields(&output);
        output = redact_jwt_tokens(&output);

        output
    }

    /// 对启动参数数组逐项脱敏，适合安全展示启动命令预览。
    pub fn sanitize_args(&self, args: &[String]) -> Vec<String> {
        let mut sanitized = Vec::with_capacity(args.len());
        let mut redact_next = false;

        for arg in args {
            if redact_next {
                sanitized.push(REDACTED_PLACEHOLDER.to_owned());
                redact_next = false;
                continue;
            }

            if arg == "--accessToken" {
                sanitized.push(arg.clone());
                redact_next = true;
            } else if arg.starts_with("--accessToken=") {
                sanitized.push(format!("--accessToken={REDACTED_PLACEHOLDER}"));
            } else {
                sanitized.push(self.sanitize(arg));
            }
        }

        sanitized
    }
}

/// 拦截文本中的 `--flag <value>` 与 `--flag=<value>`（支持引号包裹与转义）。
fn redact_flag_value(input: &str, flag: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(pos) = rest.find(flag) {
        let (head, tail) = rest.split_at(pos);
        result.push_str(head);
        result.push_str(flag);

        let after_flag = &tail[flag.len()..];
        if let Some(after_eq) = after_flag.strip_prefix('=') {
            result.push('=');
            let consumed = write_redacted_value(after_eq, &mut result);
            rest = &after_eq[consumed..];
        } else if let Some(ws_len) = leading_horiz_ws_len(after_flag) {
            result.push_str(&after_flag[..ws_len]);
            let after_ws = &after_flag[ws_len..];
            let consumed = write_redacted_value(after_ws, &mut result);
            rest = &after_ws[consumed..];
        } else {
            rest = after_flag;
        }
    }

    result.push_str(rest);
    result
}

/// 拦截文本中的 `Bearer <token>`（大小写不敏感、非标识符边界、支持引号包裹）。
fn redact_bearer_tokens(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let needle = "bearer";
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while let Some(rel) = lower[cursor..].find(needle) {
        let start = cursor + rel;
        let end = start + needle.len();
        let prev_is_ident = input[..start]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_');

        if prev_is_ident {
            result.push_str(&input[cursor..end]);
            cursor = end;
            continue;
        }

        let after_bearer = &input[end..];
        let Some(ws_len) = leading_horiz_ws_len(after_bearer) else {
            result.push_str(&input[cursor..end]);
            cursor = end;
            continue;
        };

        let value_start = end + ws_len;
        result.push_str(&input[cursor..value_start]);
        let consumed = write_redacted_value(&input[value_start..], &mut result);
        cursor = value_start + consumed;
    }

    result.push_str(&input[cursor..]);
    result
}

/// 拦截普通 JSON 与反斜杠转义 JSON 中的常见凭据字段值。
fn redact_json_credential_fields(input: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while let Some((rel, escaped, key_len)) = find_next_json_key(&input[cursor..]) {
        let key_start = cursor + rel;
        let quote_len = if escaped { 2 } else { 1 };
        let key_close = key_start + quote_len + key_len + quote_len;

        let after_key = &input[key_close..];
        let Some(after_colon) = skip_json_colon(after_key) else {
            result.push_str(&input[cursor..key_close]);
            cursor = key_close;
            continue;
        };

        let value_prefix_end = input.len() - after_colon.len();
        let quote = if escaped { "\\\"" } else { "\"" };
        let Some(after_open_quote) = after_colon.strip_prefix(quote) else {
            result.push_str(&input[cursor..value_prefix_end]);
            cursor = value_prefix_end;
            continue;
        };

        let (inner_len, close_len) = scan_json_string_inner(after_open_quote, escaped);
        let inner = &after_open_quote[..inner_len];
        result.push_str(&input[cursor..value_prefix_end]);
        result.push_str(quote);
        if inner.is_empty() || inner == REDACTED_PLACEHOLDER {
            result.push_str(inner);
        } else {
            result.push_str(REDACTED_PLACEHOLDER);
        }
        if close_len > 0 {
            result.push_str(&after_open_quote[inner_len..inner_len + close_len]);
        }
        cursor = value_prefix_end + quote.len() + inner_len + close_len;
    }

    result.push_str(&input[cursor..]);
    result
}

/// 查找下一个匹配的 JSON 凭据键（返回起始偏移、是否为转义形式与键名长度）。
fn find_next_json_key(text: &str) -> Option<(usize, bool, usize)> {
    let mut best: Option<(usize, bool, usize)> = None;
    for key in JSON_CREDENTIAL_KEYS {
        for (escaped, prefix, suffix) in [(true, "\\\"", "\\\""), (false, "\"", "\"")] {
            let pattern = format!("{prefix}{key}{suffix}");
            let mut search_from = 0usize;
            while let Some(rel) = text[search_from..].find(&pattern) {
                let pos = search_from + rel;
                // 普通模式跳过紧跟在反斜杠后的 `\"`，由转义模式处理。
                if !escaped && text[..pos].ends_with('\\') {
                    search_from = pos + 1;
                    continue;
                }
                if best.is_none_or(|(best_pos, _, _)| pos < best_pos) {
                    best = Some((pos, escaped, key.len()));
                }
                break;
            }
        }
    }
    best
}

/// 跳过 JSON 键名后的可选水平空白与冒号（及冒号后的可选水平空白）。
fn skip_json_colon(text: &str) -> Option<&str> {
    let trimmed = text.trim_start_matches([' ', '\t']);
    let after_colon = trimmed.strip_prefix(':')?;
    Some(after_colon.trim_start_matches([' ', '\t']))
}

/// 扫描 JSON 字符串值内容（支持普通 `\"` 与转义 JSON `\\\"`），返回 `(inner_len, close_quote_len)`。
fn scan_json_string_inner(text: &str, escaped: bool) -> (usize, usize) {
    let mut idx = 0usize;
    while idx < text.len() {
        let rest = &text[idx..];
        if rest.starts_with('\n') || rest.starts_with('\r') {
            return (idx, 0);
        }
        if escaped {
            if rest.starts_with("\\\\\\\"") || rest.starts_with("\\\\\\\\") {
                idx += 4;
                continue;
            }
            if rest.starts_with("\\\"") {
                return (idx, 2);
            }
        } else {
            if rest.starts_with("\\\\") || rest.starts_with("\\\"") {
                idx += 2;
                continue;
            }
            if rest.starts_with('"') {
                return (idx, 1);
            }
        }
        let Some(ch) = rest.chars().next() else {
            break;
        };
        idx += ch.len_utf8();
    }
    (text.len(), 0)
}

/// 拦截文本中标准三段式 Base64URL JWT（`eyJ...<dot>...<dot>...`）。
fn redact_jwt_tokens(input: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(pos) = rest.find("eyJ") {
        let (head, tail) = rest.split_at(pos);
        result.push_str(head);

        let candidate_len = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
            .unwrap_or(tail.len());
        let candidate = &tail[..candidate_len];

        if is_likely_jwt(candidate) {
            result.push_str(REDACTED_PLACEHOLDER);
            rest = &tail[candidate_len..];
        } else {
            result.push_str("eyJ");
            rest = &tail[3..];
        }
    }

    result.push_str(rest);
    result
}

/// 将引号包裹（保留外层引号，支持 `\"` 与未闭合引号）或未加引号的令牌写入脱敏占位符，返回消耗字节数。
fn write_redacted_value(text: &str, output: &mut String) -> usize {
    if let Some(first) = text.as_bytes().first().copied()
        && matches!(first, b'"' | b'\'')
    {
        let quote_char = first as char;
        let inner_text = &text[1..];
        let mut idx = 0usize;
        let mut closed = false;
        while idx < inner_text.len() {
            let rest = &inner_text[idx..];
            if rest.starts_with('\n') || rest.starts_with('\r') {
                break;
            }
            if first == b'"' && (rest.starts_with("\\\\") || rest.starts_with("\\\"")) {
                idx += 2;
                continue;
            }
            if rest.starts_with(quote_char) {
                closed = true;
                break;
            }
            let Some(ch) = rest.chars().next() else {
                break;
            };
            idx += ch.len_utf8();
        }
        let inner = &inner_text[..idx];
        output.push(quote_char);
        if inner.is_empty() || inner == REDACTED_PLACEHOLDER {
            output.push_str(inner);
        } else {
            output.push_str(REDACTED_PLACEHOLDER);
        }
        if closed {
            output.push(quote_char);
            return 1 + idx + 1;
        }
        return 1 + idx;
    }

    let token_len = take_token_len(text);
    if token_len > 0 {
        output.push_str(REDACTED_PLACEHOLDER);
    }
    token_len
}

/// 返回前导水平空白（空格/制表符）字节长度；无前导空白返回 `None`。
fn leading_horiz_ws_len(text: &str) -> Option<usize> {
    let len = text
        .find(|c: char| !matches!(c, ' ' | '\t'))
        .unwrap_or(text.len());
    (len > 0).then_some(len)
}

/// 判断候选字符串是否符合三段式 JWT 结构。
fn is_likely_jwt(candidate: &str) -> bool {
    let mut segments = candidate.split('.');
    let (Some(header), Some(payload), Some(signature)) =
        (segments.next(), segments.next(), segments.next())
    else {
        return false;
    };
    segments.next().is_none() && header.len() >= 8 && payload.len() >= 8 && signature.len() >= 8
}

/// 计算当前令牌值长度（遇到空白或引号/分号等常见定界符结束）。
fn take_token_len(text: &str) -> usize {
    text.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | ')' | ']'))
        .unwrap_or(text.len())
}
