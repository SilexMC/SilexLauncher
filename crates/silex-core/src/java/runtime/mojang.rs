//! Mojang 官方 Java Runtime 清单解析与零散文件并发下载（天然支持 BMCLAPI 加速）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use serde::Deserialize;
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, Result};
use crate::java::model::JavaArch;
use crate::java::runtime::manager::{JavaInstallPhase, JavaInstallProgress, JavaProgressCallback};
use crate::java::version::parse_java_major_version;
use crate::net::downloader::{
    DownloadProgressEvent, DownloadTask, Downloader, DownloaderConfig, ProgressCallback,
};
use crate::net::fetch::fetch_text_with_mirror;
use crate::net::hash::ExpectedHash;
use crate::net::mirror::{MirrorProvider, ResourceKind};
#[cfg(unix)]
use crate::sys::fs::create_validated_symlink;
use crate::sys::fs::{validate_relative_path, validate_symlink_target};

/// Mojang 官方 Java 运行时总索引地址（`piston-meta.mojang.com` 自动命中 BMCLAPI）。
const MOJANG_JAVA_RUNTIME_ALL_URL: &str = "https://piston-meta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";

#[derive(Debug, Deserialize)]
struct MojangRuntimeEntry {
    manifest: MojangManifestRef,
    version: MojangVersionInfo,
}

#[derive(Debug, Deserialize)]
struct MojangManifestRef {
    url: String,
}

#[derive(Debug, Deserialize)]
struct MojangVersionInfo {
    name: String,
}

#[derive(Debug, Deserialize)]
struct MojangRuntimeManifest {
    files: HashMap<String, MojangManifestNode>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum MojangManifestNode {
    Directory,
    File {
        downloads: MojangFileDownloads,
        #[serde(default)]
        executable: bool,
    },
    Link {
        target: String,
    },
}

#[derive(Debug, Deserialize)]
struct MojangFileDownloads {
    raw: MojangFileArtifact,
}

#[derive(Debug, Deserialize)]
struct MojangFileArtifact {
    sha1: String,
    size: u64,
    url: String,
}

/// 将当前宿主平台映射为 Mojang `all.json` 中的平台键名。
pub(super) fn current_mojang_platform_key() -> Option<&'static str> {
    let arch = JavaArch::current_host();
    if cfg!(target_os = "windows") {
        match arch {
            JavaArch::X64 => Some("windows-x64"),
            JavaArch::X86 => Some("windows-x86"),
            JavaArch::Arm64 => Some("windows-arm64"),
            JavaArch::Unknown => None,
        }
    } else if cfg!(target_os = "macos") {
        match arch {
            JavaArch::X64 => Some("mac-os"),
            JavaArch::Arm64 => Some("mac-os-arm64"),
            _ => None,
        }
    } else if cfg!(target_os = "linux") {
        match arch {
            JavaArch::X64 => Some("linux"),
            JavaArch::X86 => Some("linux-i386"),
            _ => None,
        }
    } else {
        None
    }
}

/// 按主版本号返回首选的 Mojang 组件名列表。
fn preferred_components_for_major(major: u32) -> &'static [&'static str] {
    match major {
        8 => &["jre-legacy"],
        17 => &["java-runtime-gamma", "java-runtime-beta"],
        21 => &["java-runtime-delta"],
        25 => &["java-runtime-epsilon"],
        _ => &[],
    }
}

/// 从 Mojang 官方运行时源下载并安装指定主版本的 Java 至 `staging_dir`。
pub(super) async fn download_mojang_runtime(
    major_version: u32,
    staging_dir: &Path,
    client: &reqwest::Client,
    mirror: Arc<dyn MirrorProvider>,
    cancel: CancellationToken,
    progress: Option<JavaProgressCallback>,
) -> Result<()> {
    let platform_key = current_mojang_platform_key().ok_or_else(|| CoreError::InvalidConfig {
        detail: format!(
            "Mojang runtime is not available on current platform ({} {})",
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
    })?;

    if let Some(cb) = progress.as_ref() {
        cb(JavaInstallProgress {
            phase: JavaInstallPhase::FetchingManifest,
            completed_files: 0,
            total_files: 0,
            downloaded_bytes: 0,
            total_bytes: 0,
            fraction: 0.02,
        });
    }

    let index_json = fetch_text_with_mirror(
        client,
        mirror.as_ref(),
        ResourceKind::VersionMetadata,
        MOJANG_JAVA_RUNTIME_ALL_URL,
        &cancel,
    )
    .await?;

    let all_platforms: HashMap<String, HashMap<String, Vec<MojangRuntimeEntry>>> =
        serde_json::from_str(&index_json).map_err(|err| CoreError::InvalidConfig {
            detail: format!("failed to parse Mojang java-runtime index: {err}"),
        })?;

    let components = all_platforms
        .get(platform_key)
        .ok_or_else(|| CoreError::InvalidConfig {
            detail: format!("Mojang java-runtime index has no platform '{platform_key}'"),
        })?;

    let manifest_url =
        pick_manifest_url(components, major_version).ok_or_else(|| CoreError::InvalidConfig {
            detail: format!(
                "Mojang java-runtime does not provide Java {major_version} for '{platform_key}'"
            ),
        })?;

    let manifest_json = fetch_text_with_mirror(
        client,
        mirror.as_ref(),
        ResourceKind::VersionMetadata,
        manifest_url,
        &cancel,
    )
    .await?;

    let manifest: MojangRuntimeManifest =
        serde_json::from_str(&manifest_json).map_err(|err| CoreError::InvalidConfig {
            detail: format!("failed to parse Mojang java-runtime manifest: {err}"),
        })?;

    let mut dirs_to_create: Vec<PathBuf> = Vec::new();
    let mut tasks: Vec<DownloadTask> = Vec::new();
    let mut executables: Vec<PathBuf> = Vec::new();
    let mut symlinks: Vec<(PathBuf, String)> = Vec::new();
    let mut total_bytes: u64 = 0;

    for (raw_rel, node) in manifest.files {
        let rel = validate_relative_path(&raw_rel)?;
        let dest = staging_dir.join(&rel);
        match node {
            MojangManifestNode::Directory => dirs_to_create.push(dest),
            MojangManifestNode::File {
                downloads,
                executable,
            } => {
                total_bytes = total_bytes.saturating_add(downloads.raw.size);
                if executable {
                    executables.push(dest.clone());
                }
                let task = DownloadTask::new(ResourceKind::ClientData, downloads.raw.url, dest)
                    .with_size(downloads.raw.size)
                    .with_hash(ExpectedHash::sha1(downloads.raw.sha1));
                tasks.push(task);
            }
            MojangManifestNode::Link { target } => {
                validate_symlink_target(&rel, &target)?;
                symlinks.push((rel, target));
            }
        }
    }

    for dir in dirs_to_create {
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|source| CoreError::Io { path: dir, source })?;
    }

    let total_files = tasks.len();
    let completed_files = Arc::new(AtomicUsize::new(0));
    let downloaded_bytes = Arc::new(AtomicU64::new(0));

    let dl_progress: Option<ProgressCallback> = progress.map(|cb| {
        let completed_files = Arc::clone(&completed_files);
        let downloaded_bytes = Arc::clone(&downloaded_bytes);
        Arc::new(move |evt: DownloadProgressEvent| match evt {
            DownloadProgressEvent::Completed { bytes, .. }
            | DownloadProgressEvent::Skipped { bytes, .. } => {
                let done = completed_files.fetch_add(1, Ordering::Relaxed) + 1;
                let dl = downloaded_bytes.fetch_add(bytes, Ordering::Relaxed) + bytes;
                let frac = if total_bytes > 0 {
                    (dl as f32 / total_bytes as f32).clamp(0.0, 1.0)
                } else if total_files > 0 {
                    (done as f32 / total_files as f32).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                cb(JavaInstallProgress {
                    phase: JavaInstallPhase::Downloading,
                    completed_files: done,
                    total_files,
                    downloaded_bytes: dl,
                    total_bytes,
                    fraction: 0.05 + frac * 0.90,
                });
            }
            DownloadProgressEvent::Progress { .. }
            | DownloadProgressEvent::Started { .. }
            | DownloadProgressEvent::Retrying { .. } => {}
        }) as ProgressCallback
    });

    let downloader = Downloader::new(client.clone(), mirror, DownloaderConfig::default())?;
    downloader
        .download_batch(tasks, cancel, dl_progress)
        .await?;

    #[cfg(unix)]
    {
        let staging_dir = staging_dir.to_path_buf();
        tokio::task::spawn_blocking(move || -> Result<()> {
            use std::os::unix::fs::PermissionsExt;
            for exec_path in executables {
                let meta = std::fs::metadata(&exec_path)
                    .map_err(|source| CoreError::io(&exec_path, source))?;
                let mut perms = meta.permissions();
                perms.set_mode(perms.mode() | 0o111);
                std::fs::set_permissions(&exec_path, perms)
                    .map_err(|source| CoreError::io(&exec_path, source))?;
            }
            for (link_rel, target) in symlinks {
                create_validated_symlink(&staging_dir, &link_rel, &target)?;
            }
            Ok(())
        })
        .await
        .map_err(|err| CoreError::InvalidConfig {
            detail: format!("failed to finalize Mojang runtime files: {err}"),
        })??;
    }
    #[cfg(not(unix))]
    let _ = (executables, symlinks);

    Ok(())
}

fn pick_manifest_url(
    components: &HashMap<String, Vec<MojangRuntimeEntry>>,
    major_version: u32,
) -> Option<&str> {
    for &name in preferred_components_for_major(major_version) {
        if let Some(entries) = components.get(name)
            && let Some(entry) = entries.first()
        {
            return Some(entry.manifest.url.as_str());
        }
    }

    for entries in components.values() {
        for entry in entries {
            if parse_java_major_version(&entry.version.name) == Some(major_version) {
                return Some(entry.manifest.url.as_str());
            }
        }
    }
    None
}
