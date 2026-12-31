//! Mod Loader 集成测试公共脚手架（临时目录、直连镜像、ZIP 构造、假 Java 桩与启动参数构造）。

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use silex_core::auth::{AccountKind, AccountSummary};
use silex_core::config::StorageLayout;
use silex_core::error::{CoreError, Result};
use silex_core::instance::InstanceRecord;
use silex_core::java::{JavaArch, JavaInstallation};
use silex_core::launch::{LaunchAuthContext, LaunchOptions};
use silex_core::minecraft::{RuleContext, VersionMetadata};
use silex_core::net::{MirrorProvider, ResourceKind};
use uuid::Uuid;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

pub(super) struct TempDirGuard(pub PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn new_temp_dir(prefix: &str, label: &str) -> Result<TempDirGuard> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("silex-{prefix}-{label}-{nanos}"));
    fs::create_dir_all(&dir).map_err(|source| CoreError::Io {
        path: dir.clone(),
        source,
    })?;
    Ok(TempDirGuard(dir))
}

pub(super) struct DirectMirror;

impl MirrorProvider for DirectMirror {
    fn resolve_candidates(&self, _kind: ResourceKind, official_url: &str) -> Result<Vec<String>> {
        Ok(vec![official_url.to_owned()])
    }
}

pub(super) fn build_zip_bytes(entries: &[(&str, &[u8])]) -> Result<Vec<u8>> {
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

pub(super) fn create_fake_out_java(dir: &Path) -> Result<PathBuf> {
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

pub(super) fn seed_parent_version(
    layout: &StorageLayout,
    mc_version: &str,
    json: &str,
) -> Result<()> {
    let dir = layout.shared_versions_dir().join(mc_version);
    fs::create_dir_all(&dir).map_err(|source| CoreError::Io {
        path: dir.clone(),
        source,
    })?;
    let json_path = dir.join(format!("{mc_version}.json"));
    fs::write(&json_path, json).map_err(|source| CoreError::Io {
        path: json_path,
        source,
    })?;
    let jar_path = dir.join(format!("{mc_version}.jar"));
    File::create(&jar_path).map_err(|source| CoreError::Io {
        path: jar_path,
        source,
    })?;
    Ok(())
}

pub(super) fn dummy_launch_options(
    layout: &StorageLayout,
    instance: &InstanceRecord,
    metadata: VersionMetadata,
    java_major: u32,
    raw_version: &str,
    rule_ctx: RuleContext,
) -> Result<LaunchOptions> {
    LaunchOptions::for_instance(
        layout,
        instance,
        metadata,
        JavaInstallation {
            executable: PathBuf::from("java"),
            raw_version: raw_version.to_owned(),
            major_version: java_major,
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
                offline_skin_id: None,
                offline_skin_variant: None,
            },
            access_token: None,
            authlib_injector: None,
        },
        rule_ctx,
    )
    .map(|opts| opts.with_launcher_version("0.2.0"))
}
