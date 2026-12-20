//! Java 版本字符串解析工具。

/// 从 `JAVA_VERSION` 或 `java -version` 版本字符串中提取主版本号。
///
/// 兼容旧版 `"1.8.0_402"`（返回 `8`）与新版 `"17.0.12"` / `"21"` / `"21.0.4+7"`（返回 `17` / `21`）。
pub fn parse_java_major_version(raw: &str) -> Option<u32> {
    let cleaned = raw.trim().trim_matches('"');
    let mut parts = cleaned.split(['.', '_', '-', '+']);
    let first = parts.next()?.parse::<u32>().ok()?;
    if first == 1 {
        parts.next()?.parse::<u32>().ok()
    } else {
        Some(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_legacy_and_modern_java_versions() {
        assert_eq!(parse_java_major_version("1.8.0_402"), Some(8));
        assert_eq!(parse_java_major_version("\"1.8.0_392\""), Some(8));
        assert_eq!(parse_java_major_version("17.0.12+7"), Some(17));
        assert_eq!(parse_java_major_version("21"), Some(21));
        assert_eq!(parse_java_major_version("invalid"), None);
    }
}
