//! `launch::runner` 真实子进程集成测试：双流采集脱敏、GBK 容错解码与强制终止控制。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use silex_core::Result;
use silex_core::launch::{
    DEFAULT_LOG_CHANNEL_CAPACITY, GameLogEvent, GameLogLevel, LOG_DRAIN_TIMEOUT, LogSanitizer,
    LogStream, MAX_LOG_LINE_BYTES, spawn_managed_process,
};
use silex_core::sys::REDACTED_PLACEHOLDER;

/// 构造跨平台测试命令（Windows 使用 PowerShell，Unix 使用 sh）。
fn shell_command(windows_script: &str, unix_script: &str) -> (PathBuf, Vec<String>) {
    #[cfg(windows)]
    {
        let _ = unix_script;
        (
            PathBuf::from("powershell.exe"),
            vec![
                "-NoProfile".to_owned(),
                "-NonInteractive".to_owned(),
                "-Command".to_owned(),
                windows_script.to_owned(),
            ],
        )
    }
    #[cfg(not(windows))]
    {
        let _ = windows_script;
        (
            PathBuf::from("sh"),
            vec!["-c".to_owned(), unix_script.to_owned()],
        )
    }
}

/// 收集日志通道中的全部事件。
async fn drain_logs(mut rx: tokio::sync::mpsc::Receiver<GameLogEvent>) -> Vec<GameLogEvent> {
    let mut events = Vec::new();
    while let Some(event) = rx.recv().await {
        events.push(event);
    }
    events
}

/// 返回用于测试的临时工作目录。
fn test_working_dir() -> PathBuf {
    std::env::temp_dir()
}

#[tokio::test]
async fn captures_stdout_stderr_and_sanitizes_tokens() -> Result<()> {
    let registered_token = "silex-secret-access-token-2026";
    let bearer_token = "bearer_live_secret_987654";
    let jwt_token = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3OCJ9.c2lnbmF0dXJlMTIzNA";

    let mut sanitizer = LogSanitizer::new();
    sanitizer.register_secret(registered_token);

    let win_script = format!(
        "[Console]::Out.WriteLine('[main/INFO]: auth={registered_token} Authorization: Bearer {bearer_token}'); \
         [Console]::Error.WriteLine('[main/ERROR]: session_jwt={jwt_token}');"
    );
    let unix_script = format!(
        "printf '[main/INFO]: auth={registered_token} Authorization: Bearer {bearer_token}\\n'; \
         printf '[main/ERROR]: session_jwt={jwt_token}\\n' >&2"
    );
    let (program, args) = shell_command(&win_script, &unix_script);

    let spawned = spawn_managed_process(
        &program,
        &args,
        Path::new(&test_working_dir()),
        sanitizer,
        DEFAULT_LOG_CHANNEL_CAPACITY,
    )?;

    let events = drain_logs(spawned.logs).await;
    let status = spawned.handle.wait().await?;

    assert!(status.success);
    assert!(!status.killed);
    assert_eq!(status.exit_code, Some(0));
    assert!(events.len() >= 2, "应同时采集到 stdout 与 stderr 日志");

    for event in &events {
        assert!(!event.message.contains(registered_token));
        assert!(!event.message.contains(bearer_token));
        assert!(!event.message.contains(jwt_token));
    }

    let stdout_event = events.iter().find(|e| e.stream == LogStream::Stdout);
    assert!(stdout_event.is_some(), "应包含 stdout 事件");
    if let Some(event) = stdout_event {
        assert_eq!(event.level, GameLogLevel::Info);
        assert_eq!(event.message.matches(REDACTED_PLACEHOLDER).count(), 2);
    }

    let stderr_event = events.iter().find(|e| e.stream == LogStream::Stderr);
    assert!(stderr_event.is_some(), "应包含 stderr 事件");
    if let Some(event) = stderr_event {
        assert_eq!(event.level, GameLogLevel::Error);
        assert!(event.message.contains(REDACTED_PLACEHOLDER));
    }
    Ok(())
}

#[tokio::test]
async fn decodes_raw_gbk_chinese_bytes_from_stdout() -> Result<()> {
    let expected = "错误：内存不足，无法启动游戏";
    let (encoded, _, had_errors) = encoding_rs::GBK.encode(expected);
    assert!(!had_errors);

    let mut raw_bytes = encoded.into_owned();
    raw_bytes.extend_from_slice(b"\r\n");

    let ps_bytes = raw_bytes
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let win_script = format!(
        "$b = [byte[]]@({ps_bytes}); \
         $s = [Console]::OpenStandardOutput(); \
         $s.Write($b, 0, $b.Length); \
         $s.Flush();"
    );

    let unix_octal = raw_bytes
        .iter()
        .map(|b| format!("\\{b:03o}"))
        .collect::<String>();
    let unix_script = format!("printf '{unix_octal}'");

    let (program, args) = shell_command(&win_script, &unix_script);
    let spawned = spawn_managed_process(
        &program,
        &args,
        Path::new(&test_working_dir()),
        LogSanitizer::new(),
        DEFAULT_LOG_CHANNEL_CAPACITY,
    )?;

    let events = drain_logs(spawned.logs).await;
    let status = spawned.handle.wait().await?;

    assert!(status.success);
    assert!(
        events
            .iter()
            .any(|e| e.stream == LogStream::Stdout && e.message == expected),
        "应完整还原 GBK 简体中文日志，实际事件: {events:?}"
    );
    Ok(())
}

#[tokio::test]
async fn kills_long_running_process_and_updates_running_state() -> Result<()> {
    let (program, args) = shell_command("Start-Sleep -Seconds 30", "sleep 30");
    let spawned = spawn_managed_process(
        &program,
        &args,
        Path::new(&test_working_dir()),
        LogSanitizer::new(),
        DEFAULT_LOG_CHANNEL_CAPACITY,
    )?;

    assert!(spawned.handle.pid().is_some());
    assert!(spawned.handle.is_running());

    // 连续调用两次 kill 验证幂等性
    spawned.handle.kill().await?;
    spawned.handle.kill().await?;

    // 丢弃日志接收端，避免阻塞，等待托管任务更新运行状态为 false
    drop(spawned.logs);
    let mut stopped = false;
    for _ in 0..250 {
        if !spawned.handle.is_running() {
            stopped = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(stopped, "强杀后 is_running 应在合理时间内变为 false");

    let status = spawned.handle.wait().await?;
    assert!(status.killed);
    assert!(!status.success);
    Ok(())
}

#[tokio::test]
async fn truncates_oversized_log_line_and_continues_reading() -> Result<()> {
    let oversized_len = MAX_LOG_LINE_BYTES + 4096;
    let win_script = format!(
        "[Console]::Out.WriteLine('A' * {oversized_len}); \
         [Console]::Out.WriteLine('after-huge-line');"
    );
    let unix_script = format!(
        "head -c {oversized_len} < /dev/zero | tr '\\0' 'A'; printf '\\nafter-huge-line\\n'"
    );
    let (program, args) = shell_command(&win_script, &unix_script);

    let spawned = spawn_managed_process(
        &program,
        &args,
        Path::new(&test_working_dir()),
        LogSanitizer::new(),
        DEFAULT_LOG_CHANNEL_CAPACITY,
    )?;

    let events = drain_logs(spawned.logs).await;
    let status = spawned.handle.wait().await?;
    assert!(status.success);

    let truncated = events
        .iter()
        .find(|e| e.stream == LogStream::Stdout && e.message.ends_with("... [truncated]"));
    assert!(truncated.is_some(), "超长单行应被截断并附带提示后缀");
    if let Some(ev) = truncated {
        assert!(ev.message.len() <= MAX_LOG_LINE_BYTES + 32);
    }
    assert!(
        events
            .iter()
            .any(|e| e.stream == LogStream::Stdout && e.message == "after-huge-line"),
        "超长单行之后的正常日志必须继续被采集: {events:?}"
    );
    Ok(())
}

#[tokio::test]
async fn wait_times_out_when_grandchild_holds_pipe_open() -> Result<()> {
    let win_script = concat!(
        "Start-Process -NoNewWindow -FilePath powershell.exe ",
        "-ArgumentList '-NoProfile','-NonInteractive','-Command','Start-Sleep -Seconds 15'; ",
        "[Console]::Out.WriteLine('parent-done');"
    );
    let unix_script = "(sleep 15) & echo parent-done";
    let (program, args) = shell_command(win_script, unix_script);

    let started = Instant::now();
    let spawned = spawn_managed_process(
        &program,
        &args,
        Path::new(&test_working_dir()),
        LogSanitizer::new(),
        DEFAULT_LOG_CHANNEL_CAPACITY,
    )?;
    drop(spawned.logs);

    let status = spawned.handle.wait().await?;
    let elapsed = started.elapsed();

    assert!(status.success);
    assert!(
        elapsed < LOG_DRAIN_TIMEOUT + Duration::from_secs(5),
        "held pipe grandchild must not hang wait() indefinitely, elapsed={elapsed:?}"
    );
    Ok(())
}
