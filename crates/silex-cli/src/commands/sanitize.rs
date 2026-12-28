//! `sanitize` 子命令：调用 `LogSanitizer` 对输入文本执行脱敏测试。

use silex_core::sys::sanitizer::LogSanitizer;

/// 对给定原始日志文本执行脱敏并打印到标准输出。
pub(crate) fn run(text: &str) -> silex_core::Result<()> {
    let sanitizer = LogSanitizer::new();
    println!("{}", sanitizer.sanitize(text));
    Ok(())
}
