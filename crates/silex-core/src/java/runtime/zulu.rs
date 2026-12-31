//! Azul Zulu JRE Metadata API 下载源（全面支持 Java 8/17/21/25 及 Apple Silicon Java 8）。

use std::path::Path;

use serde::Deserialize;
use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, Result};
use crate::java::model::JavaArch;
use crate::java::runtime::archive::{
    ArchiveDownloadRequest, download_archive_with_candidates, extract_archive,
};
use crate::java::runtime::manager::{JavaInstallPhase, JavaInstallProgress, JavaProgressCallback};
use crate::net::hash::ExpectedHash;

#[derive(Debug, Deserialize)]
struct ZuluPackage {
    name: String,
    download_url: String,
    #[serde(default)]
    sha256_hash: Option<String>,
}

fn zulu_os() -> Option<&'static str> {
    if cfg!(target_os = "windows") {
        Some("windows")
    } else if cfg!(target_os = "macos") {
        Some("macos")
    } else if cfg!(target_os = "linux") {
        Some("linux")
    } else {
        None
    }
}

fn zulu_arch_and_bitness() -> Option<(&'static str, &'static str)> {
    match JavaArch::current_host() {
        JavaArch::X64 => Some(("x86", "64")),
        JavaArch::Arm64 => Some(("arm", "64")),
        JavaArch::X86 => Some(("x86", "32")),
        JavaArch::Unknown => None,
    }
}

/// 从 Azul Zulu Metadata API 下载并解压指定主版本的精简 JRE 至 `staging_dir`。
pub(super) async fn download_zulu_runtime(
    major_version: u32,
    staging_dir: &Path,
    archive_path: &Path,
    client: &reqwest::Client,
    cancel: CancellationToken,
    progress: Option<JavaProgressCallback>,
) -> Result<()> {
    let os = zulu_os().ok_or_else(|| CoreError::InvalidConfig {
        detail: format!("Azul Zulu JRE unsupported OS: {}", std::env::consts::OS),
    })?;
    let (arch, bitness) = zulu_arch_and_bitness().ok_or_else(|| CoreError::InvalidConfig {
        detail: format!("Azul Zulu JRE unsupported arch: {}", std::env::consts::ARCH),
    })?;
    let archive_type = if cfg!(target_os = "windows") {
        "zip"
    } else {
        "tar.gz"
    };

    if let Some(cb) = progress.as_ref() {
        cb(JavaInstallProgress {
            phase: JavaInstallPhase::FetchingManifest,
            completed_files: 0,
            total_files: 1,
            downloaded_bytes: 0,
            total_bytes: 0,
            fraction: 0.03,
        });
    }

    let api_url = format!(
        "https://api.azul.com/metadata/v1/zulu/packages/?java_version={major_version}&os={os}&arch={arch}&hw_bitness={bitness}&archive_type={archive_type}&java_package_type=jre&javafx_bundled=false&latest=true&release_status=ga&availability_types=CA&page=1&page_size=1"
    );

    let resp = tokio::select! {
        biased;
        () = cancel.cancelled() => return Err(CoreError::Cancelled),
        res = client.get(&api_url).send() => match res {
            Ok(resp) => resp,
            Err(err) => {
                return Err(CoreError::Mirror {
                    url: api_url,
                    detail: format!("Azul Zulu metadata request failed: {err}"),
                });
            }
        },
    };
    if !resp.status().is_success() {
        return Err(CoreError::Mirror {
            url: api_url,
            detail: format!("Azul Zulu metadata returned HTTP {}", resp.status()),
        });
    }

    let packages: Vec<ZuluPackage> = resp.json().await.map_err(|err| CoreError::InvalidConfig {
        detail: format!("failed to parse Azul Zulu metadata: {err}"),
    })?;
    let pkg = packages
        .into_iter()
        .next()
        .ok_or_else(|| CoreError::InvalidConfig {
            detail: format!("Azul Zulu has no JRE {major_version} release for {os}/{arch}"),
        })?;

    let expected_hash = pkg
        .sha256_hash
        .as_deref()
        .filter(|hex| !hex.trim().is_empty())
        .map(ExpectedHash::sha256);

    download_archive_with_candidates(
        client,
        ArchiveDownloadRequest {
            candidates: std::slice::from_ref(&pkg.download_url),
            dest: archive_path,
            expected_size: None,
            expected_hash,
            cancel,
            progress: progress.as_ref(),
        },
    )
    .await?;

    if let Some(cb) = progress.as_ref() {
        cb(JavaInstallProgress {
            phase: JavaInstallPhase::Extracting,
            completed_files: 1,
            total_files: 1,
            downloaded_bytes: 0,
            total_bytes: 0,
            fraction: 0.92,
        });
    }

    let is_tar_gz = pkg.name.ends_with(".tar.gz") || pkg.name.ends_with(".tgz");
    let archive_owned = archive_path.to_path_buf();
    let staging_owned = staging_dir.to_path_buf();
    tokio::task::spawn_blocking(move || extract_archive(&archive_owned, &staging_owned, is_tar_gz))
        .await
        .map_err(|err| CoreError::InvalidConfig {
            detail: format!("extract task failed: {err}"),
        })??;

    Ok(())
}
