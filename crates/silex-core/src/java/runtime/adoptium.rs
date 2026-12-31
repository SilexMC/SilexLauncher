//! Adoptium (Eclipse Temurin) JRE REST API 下载源（支持可选清华 TUNA 镜像回退）。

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
use crate::net::policy::MirrorPolicy;

#[derive(Debug, Deserialize)]
struct AdoptiumAsset {
    binary: AdoptiumBinary,
}

#[derive(Debug, Deserialize)]
struct AdoptiumBinary {
    package: AdoptiumPackage,
}

#[derive(Debug, Deserialize)]
struct AdoptiumPackage {
    link: String,
    name: String,
    size: u64,
    checksum: String,
}

fn adoptium_os() -> Option<&'static str> {
    if cfg!(target_os = "windows") {
        Some("windows")
    } else if cfg!(target_os = "macos") {
        Some("mac")
    } else if cfg!(target_os = "linux") {
        Some("linux")
    } else {
        None
    }
}

fn adoptium_arch() -> Option<&'static str> {
    match JavaArch::current_host() {
        JavaArch::X64 => Some("x64"),
        JavaArch::Arm64 => Some("aarch64"),
        JavaArch::X86 => Some("x86"),
        JavaArch::Unknown => None,
    }
}

/// Adoptium 运行时下载请求参数。
pub(super) struct AdoptiumDownloadRequest<'a> {
    pub major_version: u32,
    pub staging_dir: &'a Path,
    pub archive_path: &'a Path,
    pub client: &'a reqwest::Client,
    pub mirror_policy: &'a MirrorPolicy,
    pub cancel: CancellationToken,
    pub progress: Option<JavaProgressCallback>,
}

/// 从 Adoptium (Eclipse Temurin) API 下载并解压指定主版本的精简 JRE 至 `staging_dir`。
pub(super) async fn download_adoptium_runtime(request: AdoptiumDownloadRequest<'_>) -> Result<()> {
    let AdoptiumDownloadRequest {
        major_version,
        staging_dir,
        archive_path,
        client,
        mirror_policy,
        cancel,
        progress,
    } = request;
    let os = adoptium_os().ok_or_else(|| CoreError::InvalidConfig {
        detail: format!("Adoptium JRE unsupported OS: {}", std::env::consts::OS),
    })?;
    let arch = adoptium_arch().ok_or_else(|| CoreError::InvalidConfig {
        detail: format!("Adoptium JRE unsupported arch: {}", std::env::consts::ARCH),
    })?;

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
        "https://api.adoptium.net/v3/assets/latest/{major_version}/hotspot?architecture={arch}&image_type=jre&os={os}&vendor=eclipse"
    );

    let resp = tokio::select! {
        biased;
        () = cancel.cancelled() => return Err(CoreError::Cancelled),
        res = client.get(&api_url).send() => match res {
            Ok(resp) => resp,
            Err(err) => {
                return Err(CoreError::Mirror {
                    url: api_url,
                    detail: format!("Adoptium metadata request failed: {err}"),
                });
            }
        },
    };
    if !resp.status().is_success() {
        return Err(CoreError::Mirror {
            url: api_url,
            detail: format!("Adoptium metadata returned HTTP {}", resp.status()),
        });
    }

    let assets: Vec<AdoptiumAsset> = resp.json().await.map_err(|err| CoreError::InvalidConfig {
        detail: format!("failed to parse Adoptium metadata: {err}"),
    })?;
    let pkg = assets
        .into_iter()
        .next()
        .map(|a| a.binary.package)
        .ok_or_else(|| CoreError::InvalidConfig {
            detail: format!("Adoptium has no JRE {major_version} release for {os}/{arch}"),
        })?;

    let mut candidates = Vec::with_capacity(2);
    if !matches!(mirror_policy, MirrorPolicy::OfficialOnly) {
        let tuna_os = if os == "mac" { "mac" } else { os };
        let tuna_url = format!(
            "https://mirrors.tuna.tsinghua.edu.cn/Adoptium/{major_version}/jre/{arch}/{tuna_os}/{}",
            pkg.name
        );
        candidates.push(tuna_url);
    }
    candidates.push(pkg.link);

    let expected_hash =
        (!pkg.checksum.trim().is_empty()).then(|| ExpectedHash::sha256(pkg.checksum));
    download_archive_with_candidates(
        client,
        ArchiveDownloadRequest {
            candidates: &candidates,
            dest: archive_path,
            expected_size: Some(pkg.size),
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
            downloaded_bytes: pkg.size,
            total_bytes: pkg.size,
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
