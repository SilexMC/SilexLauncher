//! 启动日志、命令行回显与诊断导出统一脱敏管线。
//!
//! 同时提供“会话精确敏感串替换”与“模式兜底脱敏”（`--accessToken`、`Bearer` 与标准三段式 JWT），
//! 保障玩家向社区求助或提交 Issue 时绝不泄露正版或外置登录凭据。

/// 敏感信息替换占位符。
pub const REDACTED_PLACEHOLDER: &str = "[REDACTED]";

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

        // 2. 兜底拦截命令行参数与 HTTP 授权头中的未知令牌
        output = redact_flag_value(&output, "--accessToken");
        output = redact_bearer_tokens(&output);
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
            } else if let Some(prefix) = arg.strip_prefix("--accessToken=") {
                let _ = prefix;
                sanitized.push(format!("--accessToken={REDACTED_PLACEHOLDER}"));
            } else {
                sanitized.push(self.sanitize(arg));
            }
        }

        sanitized
    }
}

/// 拦截文本中的 `--flag <value>` 与 `--flag=<value>`。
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
            let value_len = take_token_len(after_eq);
            if value_len > 0 {
                result.push_str(REDACTED_PLACEHOLDER);
                rest = &after_eq[value_len..];
            } else {
                rest = after_eq;
            }
        } else if after_flag.starts_with(char::is_whitespace) {
            let ws_len = after_flag
                .find(|c: char| !c.is_whitespace())
                .unwrap_or(after_flag.len());
            result.push_str(&after_flag[..ws_len]);
            let after_ws = &after_flag[ws_len..];
            let value_len = take_token_len(after_ws);
            if value_len > 0 {
                result.push_str(REDACTED_PLACEHOLDER);
                rest = &after_ws[value_len..];
            } else {
                rest = after_ws;
            }
        } else {
            rest = after_flag;
        }
    }

    result.push_str(rest);
    result
}

/// 拦截文本中的 `Bearer <token>`（大小写不敏感）。
fn redact_bearer_tokens(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let needle = "bearer ";
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while let Some(rel) = lower[cursor..].find(needle) {
        let start = cursor + rel;
        let value_start = start + needle.len();
        result.push_str(&input[cursor..value_start]);

        let remainder = &input[value_start..];
        let token_len = take_token_len(remainder);
        if token_len > 0 {
            result.push_str(REDACTED_PLACEHOLDER);
            cursor = value_start + token_len;
        } else {
            cursor = value_start;
        }
    }

    result.push_str(&input[cursor..]);
    result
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

/// 判断候选字符串是否符合三段式 JWT 结构。
fn is_likely_jwt(candidate: &str) -> bool {
    let mut segments = candidate.split('.');
    let Some(header) = segments.next() else {
        return false;
    };
    let Some(payload) = segments.next() else {
        return false;
    };
    let Some(signature) = segments.next() else {
        return false;
    };
    segments.next().is_none() && header.len() >= 8 && payload.len() >= 8 && signature.len() >= 8
}

/// 计算当前令牌值长度（遇到空白或引号/分号等常见定界符结束）。
fn take_token_len(text: &str) -> usize {
    text.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | ')' | ']'))
        .unwrap_or(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_registered_secrets_flags_bearer_and_jwt() {
        let mut sanitizer = LogSanitizer::new();
        sanitizer.register_secret("my-refresh-secret-999");

        let line = concat!(
            "Launch --accessToken raw_tok_123 Authorization: Bearer abcdef12345 ",
            "refresh=my-refresh-secret-999 ",
            "jwt=eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3OCJ9.c2lnbmF0dXJlMTIzNA"
        );
        let cleaned = sanitizer.sanitize(line);

        assert!(!cleaned.contains("raw_tok_123"));
        assert!(!cleaned.contains("abcdef12345"));
        assert!(!cleaned.contains("my-refresh-secret-999"));
        assert!(!cleaned.contains("eyJhbGciOiJIUzI1NiJ9"));
        assert_eq!(cleaned.matches(REDACTED_PLACEHOLDER).count(), 4);
    }

    #[test]
    fn sanitizes_launch_arg_slice() {
        let sanitizer = LogSanitizer::new();
        let args = vec![
            "--username".to_owned(),
            "Steve".to_owned(),
            "--accessToken".to_owned(),
            "secret-session-value".to_owned(),
            "--accessToken=inline-secret".to_owned(),
        ];

        let sanitized = sanitizer.sanitize_args(&args);
        assert_eq!(
            sanitized,
            vec![
                "--username",
                "Steve",
                "--accessToken",
                "[REDACTED]",
                "--accessToken=[REDACTED]",
            ]
        );
    }
}
