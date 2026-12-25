//! 受控 Java 后处理器（`ProcessorRunner`）单元与跨平台子进程集成测试。

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use silex_core::error::{CoreError, Result};
use silex_core::game::launch::sanitizer::LogSanitizer;
use silex_core::game::loader::processor::{
    InstallProfile, ProcessorRunOptions, ProcessorRunner, ProcessorSpec, expand_processor_token,
    parse_manifest_main_class, read_jar_main_class,
};
use silex_core::platform::net::{HashAlgorithm, hash_bytes};
use tokio_util::sync::CancellationToken;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn new_temp_dir(label: &str) -> Result<TempDirGuard> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("silex-proc-{label}-{nanos}"));
    fs::create_dir_all(&dir).map_err(|source| CoreError::Io {
        path: dir.clone(),
        source,
    })?;
    Ok(TempDirGuard(dir))
}

fn write_zip(path: &Path, entries: &[(&str, &[u8])]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| CoreError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let file = File::create(path).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut writer = ZipWriter::new(file);
    let opts = SimpleFileOptions::default();
    for (name, bytes) in entries {
        writer
            .start_file(*name, opts)
            .map_err(|err| CoreError::InvalidMetadata {
                detail: err.to_string(),
            })?;
        writer.write_all(bytes).map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    }
    writer.finish().map_err(|err| CoreError::InvalidMetadata {
        detail: err.to_string(),
    })?;
    Ok(())
}

/// 创建跨平台测试桩脚本模拟 Java 处理器：
/// - 收到 `WRITE:<path>:<content>` 时写入目标文件；
/// - 收到 `FAIL:<msg>` 时输出消息并以退出码 7 退出。
fn create_fake_java(dir: &Path) -> Result<PathBuf> {
    #[cfg(windows)]
    {
        let script = dir.join("fake_java.cmd");
        let body = "@echo off\r\n\
setlocal\r\n\
:loop\r\n\
if \"%~1\"==\"\" goto done\r\n\
if \"%~1\"==\"--out\" (\r\n\
  if not exist \"%~dp2\" mkdir \"%~dp2\"\r\n\
  >\"%~2\" set /p=\"%~3\"<nul\r\n\
  shift\r\n\
  shift\r\n\
  shift\r\n\
  goto loop\r\n\
)\r\n\
if \"%~1\"==\"--fail\" (\r\n\
  echo secret_token=%~2 1>&2\r\n\
  exit /b 7\r\n\
)\r\n\
shift\r\n\
goto loop\r\n\
:done\r\n\
exit /b 0\r\n";
        fs::write(&script, body).map_err(|source| CoreError::Io {
            path: script.clone(),
            source,
        })?;
        Ok(script)
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let script = dir.join("fake_java.sh");
        let body = "#!/bin/sh\n\
while [ \"$#\" -gt 0 ]; do\n\
  if [ \"$1\" = \"--out\" ]; then\n\
    mkdir -p \"$(dirname \"$2\")\"\n\
    printf \"%s\" \"$3\" > \"$2\"\n\
    shift 3\n\
  elif [ \"$1\" = \"--fail\" ]; then\n\
    echo \"secret_token=$2\" >&2\n\
    exit 7\n\
  else\n\
    shift\n\
  fi\n\
done\n\
exit 0\n";
        fs::write(&script, body).map_err(|source| CoreError::Io {
            path: script.clone(),
            source,
        })?;
        let mut perms = fs::metadata(&script)
            .map_err(|source| CoreError::Io {
                path: script.clone(),
                source,
            })?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&script, perms).map_err(|source| CoreError::Io {
            path: script.clone(),
            source,
        })?;
        Ok(script)
    }
}

#[test]
fn parses_manifest_main_class_with_folded_continuation() -> Result<()> {
    let manifest = concat!(
        "Manifest-Version: 1.0\r\n",
        "Main-Class: net.neoforged.installertools.\r\n",
        " ConsoleTool\r\n",
        "Created-By: Silex\r\n",
    );
    assert_eq!(
        parse_manifest_main_class(manifest).as_deref(),
        Some("net.neoforged.installertools.ConsoleTool")
    );

    let temp = new_temp_dir("manifest")?;
    let jar = temp.0.join("tool.jar");
    write_zip(&jar, &[("META-INF/MANIFEST.MF", manifest.as_bytes())])?;
    assert_eq!(
        read_jar_main_class(&jar)?,
        "net.neoforged.installertools.ConsoleTool"
    );
    Ok(())
}

#[test]
fn expands_processor_tokens_without_double_expansion() -> Result<()> {
    let libs = Path::new("/shared/libraries");
    let data = BTreeMap::from([
        ("SIDE".to_owned(), "client".to_owned()),
        ("TRICK".to_owned(), "{OTHER}".to_owned()),
        ("OTHER".to_owned(), "SHOULD_NOT_EXPAND".to_owned()),
    ]);

    assert_eq!(expand_processor_token("{SIDE}", &data, libs)?, "client");
    assert_eq!(expand_processor_token("'literal'", &data, libs)?, "literal");
    assert_eq!(expand_processor_token("{TRICK}", &data, libs)?, "{OTHER}");
    assert_eq!(
        expand_processor_token("{a {SIDE}", &data, libs)?,
        "{a client"
    );
    assert_eq!(expand_processor_token("{{SIDE}}", &data, libs)?, "{client}");

    let maven_path = expand_processor_token("[com.example:tool:1.0]", &data, libs)?;
    assert!(
        maven_path
            .replace('\\', "/")
            .ends_with("com/example/tool/1.0/tool-1.0.jar")
    );
    Ok(())
}

#[tokio::test]
async fn skips_server_only_and_already_valid_outputs() -> Result<()> {
    let temp = new_temp_dir("skip")?;
    let shared = temp.0.join("shared");
    let libs = shared.join("libraries");
    let output_path = libs.join("com/example/out/1.0/out-1.0.jar");
    if let Some(p) = output_path.parent() {
        fs::create_dir_all(p).map_err(|source| CoreError::Io {
            path: p.to_path_buf(),
            source,
        })?;
    }
    let content = b"already-processed";
    fs::write(&output_path, content).map_err(|source| CoreError::Io {
        path: output_path.clone(),
        source,
    })?;
    let expected_sha1 = hash_bytes(HashAlgorithm::Sha1, content);

    let installer_jar = temp.0.join("installer.jar");
    write_zip(&installer_jar, &[("data/client.lzma", b"lzma")])?;

    let profile_json = format!(
        r#"{{
            "data": {{
                "PATCH": {{ "client": "/data/client.lzma" }},
                "OUT_SHA": {{ "client": "'{expected_sha1}'" }}
            }},
            "processors": [
                {{
                    "sides": ["server"],
                    "jar": "com.example:server-only:1.0"
                }},
                {{
                    "sides": ["client"],
                    "jar": "com.example:tool:1.0",
                    "outputs": {{
                        "[com.example:out:1.0]": "{{OUT_SHA}}"
                    }}
                }}
            ]
        }}"#
    );
    let profile = InstallProfile::from_json_str(&profile_json)?;

    // 传入不存在的 Java 路径：命中预期 SHA-1 时应直接跳过而不报错。
    let opts = ProcessorRunOptions {
        shared_dir: shared,
        installer_jar_path: installer_jar,
        work_dir: temp.0.join("work"),
        minecraft_jar_path: temp.0.join("1.21.1.jar"),
        minecraft_version: "1.21.1".to_owned(),
        java_executable: temp.0.join("nonexistent-java"),
        sanitizer: LogSanitizer::new(),
    };
    let report = ProcessorRunner::run(&profile, &opts, CancellationToken::new(), None).await?;
    assert_eq!(report.total_steps, 1);
    assert_eq!(report.executed_steps, 0);
    assert_eq!(report.skipped_steps, 1);
    Ok(())
}

#[tokio::test]
async fn runs_processor_verifies_output_and_sanitizes_failure() -> Result<()> {
    let temp = new_temp_dir("exec")?;
    let shared = temp.0.join("shared");
    let libs = shared.join("libraries");
    let fake_java = create_fake_java(&temp.0)?;

    let tool_jar = libs.join("com/example/tool/1.0/tool-1.0.jar");
    write_zip(
        &tool_jar,
        &[("META-INF/MANIFEST.MF", b"Main-Class: com.example.Main\r\n")],
    )?;

    let installer_jar = temp.0.join("installer.jar");
    write_zip(&installer_jar, &[("data/client.lzma", b"lzma")])?;

    let payload = "hello-proc";
    let expected_sha1 = hash_bytes(HashAlgorithm::Sha1, payload.as_bytes());
    let ok_profile = InstallProfile::from_json_str(&format!(
        r#"{{
            "data": {{
                "OUT_SHA": {{ "client": "'{expected_sha1}'" }}
            }},
            "processors": [
                {{
                    "sides": ["client"],
                    "jar": "com.example:tool:1.0",
                    "args": ["--out", "[com.example:out:1.0]", "{payload}"],
                    "outputs": {{
                        "[com.example:out:1.0]": "{{OUT_SHA}}"
                    }}
                }}
            ]
        }}"#
    ))?;

    let opts = ProcessorRunOptions {
        shared_dir: shared.clone(),
        installer_jar_path: installer_jar.clone(),
        work_dir: temp.0.join("work"),
        minecraft_jar_path: temp.0.join("1.21.1.jar"),
        minecraft_version: "1.21.1".to_owned(),
        java_executable: fake_java,
        sanitizer: {
            let mut s = LogSanitizer::new();
            s.register_secret("TOP_SECRET_123");
            s
        },
    };
    let report = ProcessorRunner::run(&ok_profile, &opts, CancellationToken::new(), None).await?;
    assert_eq!(report.executed_steps, 1);
    assert_eq!(report.skipped_steps, 0);

    // 验证非 0 退出返回 ProcessorFailed 且错误日志完成脱敏。
    let fail_profile = InstallProfile::from_json_str(
        r#"{
            "processors": [
                {
                    "jar": "com.example:tool:1.0",
                    "args": ["--fail", "TOP_SECRET_123"]
                }
            ]
        }"#,
    )?;
    let err = ProcessorRunner::run(&fail_profile, &opts, CancellationToken::new(), None).await;
    match err {
        Err(CoreError::ProcessorFailed {
            exit_code, detail, ..
        }) => {
            assert_eq!(exit_code, Some(7));
            assert!(!detail.contains("TOP_SECRET_123"));
            assert!(detail.contains("[REDACTED]"));
        }
        other => {
            return Err(CoreError::InvalidMetadata {
                detail: format!("expected ProcessorFailed, got: {other:?}"),
            });
        }
    }

    // 验证输出摘要不匹配返回 HashMismatch。
    let bad_hash_profile = InstallProfile::from_json_str(
        r#"{
            "processors": [
                {
                    "jar": "com.example:tool:1.0",
                    "args": ["--out", "[com.example:bad:1.0]", "tampered"],
                    "outputs": {
                        "[com.example:bad:1.0]": "'0000000000000000000000000000000000000000'"
                    }
                }
            ]
        }"#,
    )?;
    let hash_err =
        ProcessorRunner::run(&bad_hash_profile, &opts, CancellationToken::new(), None).await;
    assert!(matches!(hash_err, Err(CoreError::HashMismatch { .. })));

    // 验证 /data/ 路径穿越被阻断。
    let traversal_profile = InstallProfile::from_json_str(
        r#"{
            "data": {
                "EVIL": { "client": "/data/../secret.txt" }
            }
        }"#,
    )?;
    let trav_err =
        ProcessorRunner::run(&traversal_profile, &opts, CancellationToken::new(), None).await;
    assert!(matches!(trav_err, Err(CoreError::InvalidMetadata { .. })));
    Ok(())
}

fn create_hanging_java(dir: &Path) -> Result<PathBuf> {
    #[cfg(windows)]
    {
        let script = dir.join("hang_java.cmd");
        let body = "@echo off\r\n\
echo secret=TOP_SECRET_TIMEOUT 1>&2\r\n\
ping -n 30 127.0.0.1 >nul\r\n\
exit /b 0\r\n";
        fs::write(&script, body).map_err(|source| CoreError::Io {
            path: script.clone(),
            source,
        })?;
        Ok(script)
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let script = dir.join("hang_java.sh");
        let body = "#!/bin/sh\n\
echo \"secret=TOP_SECRET_TIMEOUT\" >&2\n\
sleep 30\n\
exit 0\n";
        fs::write(&script, body).map_err(|source| CoreError::Io {
            path: script.clone(),
            source,
        })?;
        let mut perms = fs::metadata(&script)
            .map_err(|source| CoreError::Io {
                path: script.clone(),
                source,
            })?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&script, perms).map_err(|source| CoreError::Io {
            path: script.clone(),
            source,
        })?;
        Ok(script)
    }
}

#[test]
fn rejects_malicious_manifest_main_class_values() -> Result<()> {
    let invalid = [
        "-javaagent:/evil.jar",
        "@/tmp/args",
        "-Xmx1G",
        "com..Bad",
        ".Lead",
        "Trail.",
        "com/slash/Main",
        "com.a b",
        "com.a\tb",
        "com.1bad.Main",
        "",
    ];
    for candidate in invalid {
        let manifest = format!("Manifest-Version: 1.0\r\nMain-Class: {candidate}\r\n");
        assert_eq!(parse_manifest_main_class(&manifest), None, "{candidate:?}");
    }

    assert_eq!(
        parse_manifest_main_class("Main-Class: com.example.Outer$Inner_1\r\n").as_deref(),
        Some("com.example.Outer$Inner_1")
    );

    // 首个 Main-Class 非法时不得继续扫描后续合法行。
    let shadowed = concat!(
        "Manifest-Version: 1.0\r\n",
        "Main-Class: -javaagent:/evil.jar\r\n",
        "Main-Class: com.example.Good\r\n",
    );
    assert_eq!(parse_manifest_main_class(shadowed), None);

    let temp = new_temp_dir("evil-manifest")?;
    let jar = temp.0.join("evil.jar");
    write_zip(
        &jar,
        &[(
            "META-INF/MANIFEST.MF",
            b"Main-Class: -javaagent:/evil.jar\r\n",
        )],
    )?;
    assert!(matches!(
        read_jar_main_class(&jar),
        Err(CoreError::InvalidMetadata { .. })
    ));
    Ok(())
}

#[tokio::test]
async fn rejects_processor_outputs_escaping_allowed_roots() -> Result<()> {
    let temp = new_temp_dir("oracle")?;
    let shared = temp.0.join("shared");
    let work = temp.0.join("work");
    fs::create_dir_all(&shared).map_err(|source| CoreError::Io {
        path: shared.clone(),
        source,
    })?;
    fs::create_dir_all(&work).map_err(|source| CoreError::Io {
        path: work.clone(),
        source,
    })?;

    let outside = temp.0.join("outside.txt");
    fs::write(&outside, b"secret-outside").map_err(|source| CoreError::Io {
        path: outside.clone(),
        source,
    })?;
    let outside_sha1 = hash_bytes(HashAlgorithm::Sha1, b"secret-outside");

    let installer_jar = temp.0.join("installer.jar");
    write_zip(&installer_jar, &[("data/dummy.txt", b"ok")])?;
    let opts = ProcessorRunOptions {
        shared_dir: shared,
        installer_jar_path: installer_jar,
        work_dir: work,
        minecraft_jar_path: temp.0.join("1.21.1.jar"),
        minecraft_version: "1.21.1".to_owned(),
        java_executable: temp.0.join("nonexistent-java"),
        sanitizer: LogSanitizer::new(),
    };

    let abs_profile = InstallProfile {
        processors: vec![ProcessorSpec {
            sides: vec!["client".to_owned()],
            jar: "com.example:tool:1.0".to_owned(),
            classpath: Vec::new(),
            args: Vec::new(),
            outputs: BTreeMap::from([(
                outside.to_string_lossy().into_owned(),
                format!("'{outside_sha1}'"),
            )]),
        }],
        ..Default::default()
    };
    let abs_err = ProcessorRunner::run(&abs_profile, &opts, CancellationToken::new(), None).await;
    assert!(matches!(abs_err, Err(CoreError::InvalidMetadata { .. })));

    let trav_profile = InstallProfile {
        processors: vec![ProcessorSpec {
            sides: vec!["client".to_owned()],
            jar: "com.example:tool:1.0".to_owned(),
            classpath: Vec::new(),
            args: Vec::new(),
            outputs: BTreeMap::from([(
                "{ROOT}/../outside.txt".to_owned(),
                format!("'{outside_sha1}'"),
            )]),
        }],
        ..Default::default()
    };
    let trav_err = ProcessorRunner::run(&trav_profile, &opts, CancellationToken::new(), None).await;
    assert!(matches!(trav_err, Err(CoreError::InvalidMetadata { .. })));
    Ok(())
}

#[tokio::test]
async fn times_out_hanging_processor_and_sanitizes_tail() -> Result<()> {
    let temp = new_temp_dir("timeout")?;
    let shared = temp.0.join("shared");
    let libs = shared.join("libraries");
    let hang_java = create_hanging_java(&temp.0)?;
    let tool_jar = libs.join("com/example/hang/1.0/hang-1.0.jar");
    write_zip(
        &tool_jar,
        &[("META-INF/MANIFEST.MF", b"Main-Class: com.example.Hang\r\n")],
    )?;
    let installer_jar = temp.0.join("installer.jar");
    write_zip(&installer_jar, &[("data/dummy.txt", b"ok")])?;

    let profile = InstallProfile {
        processors: vec![ProcessorSpec {
            sides: vec!["client".to_owned()],
            jar: "com.example:hang:1.0".to_owned(),
            classpath: Vec::new(),
            args: Vec::new(),
            outputs: BTreeMap::new(),
        }],
        ..Default::default()
    };
    let mut sanitizer = LogSanitizer::new();
    sanitizer.register_secret("TOP_SECRET_TIMEOUT");
    let opts = ProcessorRunOptions {
        shared_dir: shared,
        installer_jar_path: installer_jar,
        work_dir: temp.0.join("work"),
        minecraft_jar_path: temp.0.join("1.21.1.jar"),
        minecraft_version: "1.21.1".to_owned(),
        java_executable: hang_java,
        sanitizer,
    };

    let started = Instant::now();
    let res = ProcessorRunner::run_with_timeout(
        &profile,
        &opts,
        Duration::from_millis(300),
        CancellationToken::new(),
        None,
    )
    .await;
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_secs(10), "took {elapsed:?}");
    match res {
        Err(CoreError::ProcessorFailed {
            exit_code: None,
            detail,
            ..
        }) => {
            assert!(detail.contains("timed out"), "detail={detail}");
            assert!(!detail.contains("TOP_SECRET_TIMEOUT"), "detail={detail}");
        }
        other => {
            return Err(CoreError::InvalidMetadata {
                detail: format!("expected timed-out ProcessorFailed, got: {other:?}"),
            });
        }
    }
    Ok(())
}
