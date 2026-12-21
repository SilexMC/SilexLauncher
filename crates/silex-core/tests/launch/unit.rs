//! `launch` 子模块（`authlib`、`encoding`、`runner`、`sanitizer`）单元测试。

use std::path::PathBuf;

use silex_core::auth::{AccountKind, AccountSummary};
use silex_core::error::CoreError;
use silex_core::launch::{
    AuthlibInjectorArtifact, AuthlibInjectorSpec, GameLogLevel, LogSanitizer, LogStream,
    REDACTED_PLACEHOLDER, decode_log_line, infer_log_level,
};
use uuid::Uuid;

#[test]
fn builds_authlib_injector_jvm_args() {
    let spec = AuthlibInjectorSpec {
        jar_path: PathBuf::from("tools/authlib-injector.jar"),
        api_root: "https://littleskin.cn/api/yggdrasil/".to_owned(),
        prefetched_base64: Some("eyJtZXRhIjp7fX0=".to_owned()),
    };

    let args = spec.to_jvm_args();
    assert_eq!(args.len(), 2);
    assert!(args[0].starts_with("-javaagent:"));
    assert!(args[0].ends_with("=https://littleskin.cn/api/yggdrasil/"));
    assert_eq!(
        args[1],
        "-Dauthlibinjector.yggdrasil.prefetched=eyJtZXRhIjp7fX0="
    );
}

#[test]
fn spec_from_account_only_matches_yggdrasil() {
    let ygg = AccountSummary {
        record_id: Uuid::new_v4(),
        username: "SkinPlayer".to_owned(),
        profile_uuid: Uuid::new_v4(),
        kind: AccountKind::Yggdrasil {
            api_root: "https://skin.example.invalid/api/yggdrasil/".to_owned(),
            prefetched_base64: Some("e30=".to_owned()),
        },
        skin_url: None,
        token_expires_at: None,
    };
    let spec = AuthlibInjectorSpec::from_account(&ygg, PathBuf::from("ai.jar"));
    assert!(spec.is_some());
    if let Some(spec) = spec {
        assert_eq!(
            spec.to_jvm_args(),
            vec![
                "-javaagent:ai.jar=https://skin.example.invalid/api/yggdrasil/",
                "-Dauthlibinjector.yggdrasil.prefetched=e30=",
            ]
        );
    }

    let offline = AccountSummary {
        record_id: Uuid::new_v4(),
        username: "Steve".to_owned(),
        profile_uuid: Uuid::new_v4(),
        kind: AccountKind::Offline,
        skin_url: None,
        token_expires_at: None,
    };
    assert!(AuthlibInjectorSpec::from_account(&offline, PathBuf::from("ai.jar")).is_none());
}

#[test]
fn artifact_parser_rejects_invalid_sha256() {
    let bad_json = r#"{
        "build_number": 55,
        "version": "1.2.5",
        "download_url": "https://authlib-injector.yushi.moe/artifact/55/authlib-injector-1.2.5.jar",
        "checksums": { "sha256": "not-a-valid-sha256" }
    }"#;
    let err = AuthlibInjectorArtifact::from_json_str(bad_json);
    assert!(matches!(err, Err(CoreError::InvalidMetadata { .. })));
}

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

#[test]
fn infers_minecraft_and_generic_log_levels() {
    assert_eq!(
        infer_log_level(
            LogStream::Stdout,
            "[12:00:00] [main/INFO]: Setting user: Steve"
        ),
        GameLogLevel::Info
    );
    assert_eq!(
        infer_log_level(
            LogStream::Stdout,
            "[12:00:01] [Render thread/WARN]: Missing sound"
        ),
        GameLogLevel::Warn
    );
    assert_eq!(
        infer_log_level(LogStream::Stdout, "[12:00:02] [main/ERROR]: Crash report"),
        GameLogLevel::Error
    );
    assert_eq!(
        infer_log_level(LogStream::Stdout, "[DEBUG] texture atlas stitched"),
        GameLogLevel::Debug
    );
    assert_eq!(
        infer_log_level(LogStream::Stdout, "plain output line"),
        GameLogLevel::Unknown
    );
    assert_eq!(
        infer_log_level(LogStream::Stderr, "plain stderr output"),
        GameLogLevel::Error
    );
}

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
