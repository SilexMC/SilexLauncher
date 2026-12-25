//! NeoForge 版本列表查询与迷你安装器端到端测试。

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use silex_core::auth::{AccountKind, AccountSummary};
use silex_core::config::{ProxyConfig, StorageLayout};
use silex_core::error::{CoreError, Result};
use silex_core::instance::{CreateInstanceRequest, InstanceManager, LoaderKind};
use silex_core::java::{JavaArch, JavaInstallation};
use silex_core::launch::{LaunchAuthContext, LaunchOptions, build_launch_command};
use silex_core::loader::{
    InstanceBinding, NeoForgeInstallOptions, NeoForgeInstaller, filter_neoforge_versions,
    neoforge_version_prefix,
};
use silex_core::minecraft::{OsArch, OsName, RuleContext, resolve_version_metadata};
use silex_core::net::{
    DownloaderConfig, HashAlgorithm, MirrorProvider, ResourceKind, build_http_client_for_proxy,
    hash_bytes,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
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
    let dir = std::env::temp_dir().join(format!("silex-neoforge-test-{label}-{nanos}"));
    fs::create_dir_all(&dir).map_err(|source| CoreError::Io {
        path: dir.clone(),
        source,
    })?;
    Ok(TempDirGuard(dir))
}

struct DirectMirror;

impl MirrorProvider for DirectMirror {
    fn resolve_candidates(&self, _kind: ResourceKind, official_url: &str) -> Result<Vec<String>> {
        Ok(vec![official_url.to_owned()])
    }
}

fn build_zip_bytes(entries: &[(&str, &[u8])]) -> Result<Vec<u8>> {
    let mut buffer = std::io::Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut buffer);
        let opts = SimpleFileOptions::default();
        for (name, bytes) in entries {
            writer
                .start_file(*name, opts)
                .map_err(|err| CoreError::InvalidMetadata {
                    detail: err.to_string(),
                })?;
            writer
                .write_all(bytes)
                .map_err(|err| CoreError::InvalidMetadata {
                    detail: err.to_string(),
                })?;
        }
        writer.finish().map_err(|err| CoreError::InvalidMetadata {
            detail: err.to_string(),
        })?;
    }
    Ok(buffer.into_inner())
}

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
fn filters_modern_and_legacy_neoforge_versions() {
    assert_eq!(neoforge_version_prefix("1.21").as_deref(), Some("21.0."));
    assert_eq!(neoforge_version_prefix("1.21.4").as_deref(), Some("21.4."));

    let modern_raw = vec![
        "21.0.10-beta".to_owned(),
        "21.1.80".to_owned(),
        "21.1.90".to_owned(),
        "21.4.1".to_owned(),
    ];
    let modern = filter_neoforge_versions(
        "1.21.1",
        &modern_raw,
        "https://maven.neoforged.net/releases",
    );
    assert_eq!(modern.len(), 2);
    assert_eq!(modern[0].version, "21.1.90");
    assert_eq!(modern[1].version, "21.1.80");
    assert!(!modern[0].is_legacy_forge);

    let legacy_raw = vec![
        "1.20.1-47.1.82".to_owned(),
        "1.20.1-47.1.99".to_owned(),
        "1.20.1-47.1.106".to_owned(),
    ];
    let legacy = filter_neoforge_versions(
        "1.20.1",
        &legacy_raw,
        "https://maven.neoforged.net/releases",
    );
    assert_eq!(legacy.len(), 2);
    assert_eq!(legacy[0].version, "47.1.106");
    assert_eq!(legacy[0].raw_version, "1.20.1-47.1.106");
    assert!(legacy[0].is_legacy_forge);
}

#[tokio::test]
async fn list_and_install_neoforge_end_to_end() -> Result<()> {
    let temp = new_temp_dir("e2e")?;
    let layout = StorageLayout::new(&temp.0);
    let server = MockServer::start().await;
    let base = server.uri();

    // 预置原版 1.21.1 JSON 与 client.jar。
    let parent_dir = layout.shared_versions_dir().join("1.21.1");
    fs::create_dir_all(&parent_dir).map_err(|source| CoreError::Io {
        path: parent_dir.clone(),
        source,
    })?;
    let parent_json = r#"{
        "id": "1.21.1",
        "type": "release",
        "mainClass": "net.minecraft.client.main.Main",
        "assets": "17",
        "javaVersion": { "majorVersion": 21 },
        "arguments": {
            "game": ["--username", "${auth_player_name}", "--version", "${version_name}"],
            "jvm": ["-Djava.library.path=${natives_directory}", "-cp", "${classpath}"]
        },
        "libraries": []
    }"#;
    fs::write(parent_dir.join("1.21.1.json"), parent_json).map_err(|source| CoreError::Io {
        path: parent_dir.join("1.21.1.json"),
        source,
    })?;
    File::create(parent_dir.join("1.21.1.jar")).map_err(|source| CoreError::Io {
        path: parent_dir.join("1.21.1.jar"),
        source,
    })?;

    // 准备假 Java 桩与迷你工具 JAR。
    let fake_java = create_fake_java(&temp.0)?;
    let tool_jar_bytes = build_zip_bytes(&[(
        "META-INF/MANIFEST.MF",
        b"Main-Class: net.neoforged.tool.Main\r\n",
    )])?;
    let out_payload = "neoforge-patched";
    let out_sha1 = hash_bytes(HashAlgorithm::Sha1, out_payload.as_bytes());

    let install_profile = format!(
        r#"{{
            "spec": 1,
            "profile": "neoforge",
            "version": "neoforge-21.1.90",
            "minecraft": "1.21.1",
            "json": "/version.json",
            "data": {{
                "OUT_SHA": {{ "client": "'{out_sha1}'" }}
            }},
            "libraries": [
                {{ "name": "net.neoforged.tool:installer:1.0", "url": "{base}/releases/" }}
            ],
            "processors": [
                {{
                    "sides": ["client"],
                    "jar": "net.neoforged.tool:installer:1.0",
                    "args": ["--out", "[net.neoforged:patched:1.0]", "{out_payload}"],
                    "outputs": {{
                        "[net.neoforged:patched:1.0]": "{{OUT_SHA}}"
                    }}
                }}
            ]
        }}"#
    );
    let version_json = format!(
        r#"{{
            "id": "neoforge-21.1.90",
            "inheritsFrom": "1.21.1",
            "type": "release",
            "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
            "arguments": {{
                "game": ["--fml.neoForgeVersion", "21.1.90"],
                "jvm": []
            }},
            "libraries": [
                {{ "name": "net.neoforged.fancymodloader:loader:4.0.34", "url": "{base}/releases/" }}
            ]
        }}"#
    );
    let installer_bytes = build_zip_bytes(&[
        ("install_profile.json", install_profile.as_bytes()),
        ("version.json", version_json.as_bytes()),
        (
            "maven/net/neoforged/tool/installer/1.0/installer-1.0.jar",
            &tool_jar_bytes,
        ),
    ])?;

    Mock::given(method("GET"))
        .and(path("/api/maven/versions/releases/net/neoforged/neoforge"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(r#"{"versions":["21.1.80","21.1.90","21.4.0"]}"#),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/releases/net/neoforged/neoforge/21.1.90/neoforge-21.1.90-installer.jar",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(installer_bytes))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/releases/net/neoforged/tool/installer/1.0/installer-1.0.jar",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(tool_jar_bytes))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/releases/net/neoforged/fancymodloader/loader/4.0.34/loader-4.0.34.jar",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"fml-loader".to_vec()))
        .mount(&server)
        .await;

    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let installer =
        NeoForgeInstaller::new(client, Arc::new(DirectMirror), DownloaderConfig::default())?;

    let list = installer
        .list_versions(
            "1.21.1",
            Some(&format!("{base}/api/maven/versions/releases")),
            Some(&format!("{base}/releases")),
            CancellationToken::new(),
        )
        .await?;
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].version, "21.1.90");

    let manager = InstanceManager::new(layout.clone());
    let inst = manager.create(CreateInstanceRequest::new("NeoForge 实例", "1.21.1"))?;
    let rule_ctx = RuleContext::for_platform(OsName::Windows, OsArch::X64);
    let opts = NeoForgeInstallOptions::for_storage(&layout, fake_java, rule_ctx.clone())
        .with_maven_base_url(format!("{base}/releases"))
        .with_instance_binding(InstanceBinding::new(layout.clone(), &inst.manifest.id));

    let report = installer
        .install("1.21.1", "21.1.90", &opts, CancellationToken::new(), None)
        .await?;
    assert_eq!(report.version_id, "neoforge-21.1.90");
    assert_eq!(report.extracted_maven_files, 1);
    assert_eq!(report.processor_report.executed_steps, 1);
    assert!(
        layout
            .shared_libraries_dir()
            .join("net/neoforged/patched/1.0/patched-1.0.jar")
            .is_file()
    );

    let updated = manager.get(&inst.manifest.id)?;
    assert_eq!(updated.manifest.loader.kind, LoaderKind::NeoForge);
    assert_eq!(updated.manifest.loader.version.as_deref(), Some("21.1.90"));

    let merged = resolve_version_metadata(
        &layout.shared_versions_dir(),
        updated.manifest.launch_version_id(),
    )?;
    let launch_opts = LaunchOptions::for_instance(
        &layout,
        &updated,
        merged,
        JavaInstallation {
            executable: PathBuf::from("java"),
            raw_version: "21.0.5".to_owned(),
            major_version: 21,
            vendor: None,
            arch: JavaArch::X64,
        },
        LaunchAuthContext {
            account: AccountSummary {
                record_id: Uuid::nil(),
                username: "Steve".to_owned(),
                profile_uuid: Uuid::nil(),
                kind: AccountKind::Offline,
                skin_url: None,
                token_expires_at: None,
            },
            access_token: None,
            authlib_injector: None,
        },
        rule_ctx,
        "0.2.0",
    )?;
    let cmd = build_launch_command(&launch_opts)?;
    assert!(
        cmd.raw_args()
            .iter()
            .any(|a| a == "cpw.mods.bootstraplauncher.BootstrapLauncher")
    );
    assert!(cmd.raw_args().iter().any(|a| a == "--fml.neoForgeVersion"));
    Ok(())
}
