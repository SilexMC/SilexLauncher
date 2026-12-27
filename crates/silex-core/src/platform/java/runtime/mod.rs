//! 托管 Java 运行时下载与管理（支持 Mojang 官方源 / BMCLAPI、Adoptium Temurin、Azul Zulu）。

mod adoptium;
mod archive;
mod mojang;
pub mod scan;
mod zulu;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::{CoreError, Result};
use crate::platform::java::model::{JavaArch, JavaInstallation};
use crate::platform::java::runtime::adoptium::download_adoptium_runtime;
use crate::platform::java::runtime::archive::promote_staging_dir;
use crate::platform::java::runtime::mojang::{
    current_mojang_platform_key, download_mojang_runtime,
};
use crate::platform::java::runtime::zulu::download_zulu_runtime;
use crate::platform::java::version::inspect_java_executable;
use crate::platform::net::hash::{ExpectedHash, verify_file};
use crate::platform::net::mirror::{MirrorPolicy, MirrorProvider};

pub use scan::{
    detect_all_javas, find_java_executable_in_dir, is_managed_runtime_path, remove_managed_runtime,
    scan_managed_runtimes,
};

/// 托管 Java 运行时下载源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JavaRuntimeSource {
    /// 自动选择最优下载源并支持跨源回退（8/17/21 优先 Mojang+BMCLAPI，25 优先 Adoptium，macOS ARM64 Java 8 优先 Zulu）。
    #[default]
    Auto,
    /// Mojang 官方 Runtime（经由当前镜像策略 / BMCLAPI 加速）。
    Mojang,
    /// Adoptium (Eclipse Temurin) 精简 JRE（国内自动尝试清华 TUNA 镜像并回退官方源）。
    Adoptium,
    /// Azul Zulu 精简 JRE（完整覆盖 Java 8/17/21/25 与 Apple Silicon）。
    AzulZulu,
}

impl JavaRuntimeSource {
    /// 返回用于目录命名的安全小写标识。
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Mojang => "mojang",
            Self::Adoptium => "adoptium",
            Self::AzulZulu => "zulu",
        }
    }
}

/// 托管 Java 安装进度阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JavaInstallPhase {
    /// 获取远程元数据清单。
    FetchingManifest,
    /// 下载运行时文件或压缩包。
    Downloading,
    /// 解压归档并配置可执行权限。
    Extracting,
    /// 校验已安装的 `java` 可执行文件。
    Verifying,
}

/// 托管 Java 安装实时进度快照。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JavaInstallProgress {
    /// 当前阶段。
    pub phase: JavaInstallPhase,
    /// 已完成文件数。
    pub completed_files: usize,
    /// 总文件数。
    pub total_files: usize,
    /// 已下载字节数。
    pub downloaded_bytes: u64,
    /// 预期总字节数（未知时为 0）。
    pub total_bytes: u64,
    /// 归一化整体进度（`0.0..=1.0`）。
    pub fraction: f32,
}

/// 托管 Java 安装进度回调。
pub type JavaProgressCallback = Arc<dyn Fn(JavaInstallProgress) + Send + Sync>;

/// 推荐可供一键下载的托管 Java 规格。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadableJavaSpec {
    /// Java 主版本号（例如 `25`、`21`、`17`、`8`）。
    pub major_version: u32,
}

/// 返回启动器内置推荐下载的 Java 主版本列表（按新到旧排序）。
pub const fn recommended_downloadable_javas() -> &'static [DownloadableJavaSpec] {
    &[
        DownloadableJavaSpec { major_version: 25 },
        DownloadableJavaSpec { major_version: 21 },
        DownloadableJavaSpec { major_version: 17 },
        DownloadableJavaSpec { major_version: 8 },
    ]
}

/// 根据目标主版本与用户所选源，计算按优先级排列的候选下载源顺序。
pub fn resolve_source_order(
    major_version: u32,
    preferred: JavaRuntimeSource,
) -> Vec<JavaRuntimeSource> {
    match preferred {
        JavaRuntimeSource::Mojang => vec![JavaRuntimeSource::Mojang],
        JavaRuntimeSource::Adoptium => vec![JavaRuntimeSource::Adoptium],
        JavaRuntimeSource::AzulZulu => vec![JavaRuntimeSource::AzulZulu],
        JavaRuntimeSource::Auto => {
            if cfg!(target_os = "macos")
                && JavaArch::current_host() == JavaArch::Arm64
                && major_version == 8
            {
                return vec![JavaRuntimeSource::AzulZulu, JavaRuntimeSource::Adoptium];
            }
            if major_version >= 25 || current_mojang_platform_key().is_none() {
                return vec![
                    JavaRuntimeSource::Adoptium,
                    JavaRuntimeSource::AzulZulu,
                    JavaRuntimeSource::Mojang,
                ];
            }
            vec![
                JavaRuntimeSource::Mojang,
                JavaRuntimeSource::Adoptium,
                JavaRuntimeSource::AzulZulu,
            ]
        }
    }
}

/// 下载并安装指定主版本的托管 Java 运行时至 `runtimes_dir`（`<silex_root>/shared/runtimes`）。
///
/// 全程在独立 `.staging` 目录中下载解压，验收通过后再原子切换至最终目录；
/// 若中途取消或失败，自动清理临时文件与目录，不留脏数据。
#[allow(clippy::too_many_arguments)]
pub async fn install_managed_java(
    major_version: u32,
    source: JavaRuntimeSource,
    runtimes_dir: &Path,
    client: &reqwest::Client,
    mirror: Arc<dyn MirrorProvider>,
    mirror_policy: &MirrorPolicy,
    cancel: CancellationToken,
    progress: Option<JavaProgressCallback>,
) -> Result<JavaInstallation> {
    tokio::fs::create_dir_all(runtimes_dir)
        .await
        .map_err(|source_err| CoreError::Io {
            path: runtimes_dir.to_path_buf(),
            source: source_err,
        })?;

    let order = resolve_source_order(major_version, source);
    let mut last_err: Option<CoreError> = None;

    for candidate in order {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        let dir_name = format!("java-{major_version}-{}", candidate.slug());
        let final_dir = runtimes_dir.join(&dir_name);
        let staging_dir = runtimes_dir.join(format!("{dir_name}-{}.staging", Uuid::new_v4()));
        let archive_path = runtimes_dir.join(format!("{dir_name}-{}.archive.part", Uuid::new_v4()));

        let attempt = run_single_source(
            major_version,
            candidate,
            &staging_dir,
            &archive_path,
            client,
            Arc::clone(&mirror),
            mirror_policy,
            cancel.clone(),
            progress.clone(),
        )
        .await;

        let _ = tokio::fs::remove_file(&archive_path).await;

        match attempt {
            Ok(()) => {
                if let Some(cb) = progress.as_ref() {
                    cb(JavaInstallProgress {
                        phase: JavaInstallPhase::Verifying,
                        completed_files: 1,
                        total_files: 1,
                        downloaded_bytes: 0,
                        total_bytes: 0,
                        fraction: 0.96,
                    });
                }

                let staging_for_promote = staging_dir.clone();
                let final_for_promote = final_dir.clone();
                let verified = tokio::task::spawn_blocking(move || -> Result<JavaInstallation> {
                    promote_staging_dir(&staging_for_promote, &final_for_promote)?;
                    let exec =
                        find_java_executable_in_dir(&final_for_promote).ok_or_else(|| {
                            CoreError::InvalidConfig {
                                detail: format!(
                                    "installed Java {major_version} runtime missing java executable in '{}'",
                                    final_for_promote.display()
                                ),
                            }
                        })?;
                    inspect_java_executable(&exec).ok_or_else(|| CoreError::InvalidConfig {
                        detail: format!(
                            "failed to inspect installed Java {major_version} at '{}'",
                            exec.display()
                        ),
                    })
                })
                .await
                .map_err(|err| CoreError::InvalidConfig {
                    detail: format!("verify task failed: {err}"),
                })?;

                match verified {
                    Ok(install) => {
                        if let Some(cb) = progress.as_ref() {
                            cb(JavaInstallProgress {
                                phase: JavaInstallPhase::Verifying,
                                completed_files: 1,
                                total_files: 1,
                                downloaded_bytes: 0,
                                total_bytes: 0,
                                fraction: 1.0,
                            });
                        }
                        return Ok(install);
                    }
                    Err(err) => {
                        let _ = tokio::fs::remove_dir_all(&staging_dir).await;
                        last_err = Some(err);
                    }
                }
            }
            Err(CoreError::Cancelled) => {
                let _ = tokio::fs::remove_dir_all(&staging_dir).await;
                return Err(CoreError::Cancelled);
            }
            Err(err) => {
                let _ = tokio::fs::remove_dir_all(&staging_dir).await;
                tracing::warn!(
                    major_version,
                    source = candidate.slug(),
                    error = %err,
                    "Java runtime download attempt failed, trying next source if available"
                );
                last_err = Some(err);
            }
        }
    }

    Err(last_err.unwrap_or_else(|| CoreError::InvalidConfig {
        detail: format!("no Java runtime source available for Java {major_version}"),
    }))
}

#[allow(clippy::too_many_arguments)]
async fn run_single_source(
    major_version: u32,
    source: JavaRuntimeSource,
    staging_dir: &Path,
    archive_path: &Path,
    client: &reqwest::Client,
    mirror: Arc<dyn MirrorProvider>,
    mirror_policy: &MirrorPolicy,
    cancel: CancellationToken,
    progress: Option<JavaProgressCallback>,
) -> Result<()> {
    tokio::fs::create_dir_all(staging_dir)
        .await
        .map_err(|err| CoreError::Io {
            path: staging_dir.to_path_buf(),
            source: err,
        })?;

    match source {
        JavaRuntimeSource::Mojang => {
            download_mojang_runtime(major_version, staging_dir, client, mirror, cancel, progress)
                .await
        }
        JavaRuntimeSource::Adoptium => {
            download_adoptium_runtime(
                major_version,
                staging_dir,
                archive_path,
                client,
                mirror_policy,
                cancel,
                progress,
            )
            .await
        }
        JavaRuntimeSource::AzulZulu => {
            download_zulu_runtime(
                major_version,
                staging_dir,
                archive_path,
                client,
                cancel,
                progress,
            )
            .await
        }
        JavaRuntimeSource::Auto => Err(CoreError::InvalidConfig {
            detail: "Auto source must be resolved before execution".to_owned(),
        }),
    }
}

/// 按候选 URL 顺序流式下载归档文件至 `dest`，支持取消、字节进度回调与可选 SHA-256 校验。
pub(super) async fn download_archive_with_candidates(
    client: &reqwest::Client,
    candidates: &[String],
    dest: &Path,
    expected_size: Option<u64>,
    expected_hash: Option<ExpectedHash>,
    cancel: CancellationToken,
    progress: Option<JavaProgressCallback>,
) -> Result<()> {
    let mut last_err = String::new();
    let mut last_url = String::new();

    for url in candidates {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        last_url = url.clone();

        let _ = tokio::fs::remove_file(dest).await;
        match stream_single_archive(client, url, dest, expected_size, &cancel, progress.as_ref())
            .await
        {
            Ok(()) => {
                if verify_file(dest, expected_size, expected_hash.as_ref()).await? {
                    return Ok(());
                }
                last_err = "archive checksum or size verification failed".to_owned();
            }
            Err(CoreError::Cancelled) => {
                let _ = tokio::fs::remove_file(dest).await;
                return Err(CoreError::Cancelled);
            }
            Err(err) => {
                last_err = err.to_string();
            }
        }
    }

    let _ = tokio::fs::remove_file(dest).await;
    Err(CoreError::DownloadFailed {
        url: last_url,
        path: dest.to_path_buf(),
        detail: last_err,
    })
}

async fn stream_single_archive(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    expected_size: Option<u64>,
    cancel: &CancellationToken,
    progress: Option<&JavaProgressCallback>,
) -> Result<()> {
    let mut resp = tokio::select! {
        biased;
        () = cancel.cancelled() => return Err(CoreError::Cancelled),
        res = client.get(url).send() => res.map_err(|err| CoreError::DownloadFailed {
            url: url.to_owned(),
            path: dest.to_path_buf(),
            detail: format!("request error: {err}"),
        })?,
    };

    if !resp.status().is_success() {
        return Err(CoreError::DownloadFailed {
            url: url.to_owned(),
            path: dest.to_path_buf(),
            detail: format!("unexpected HTTP status {}", resp.status()),
        });
    }

    let total_bytes = expected_size.or_else(|| resp.content_length()).unwrap_or(0);
    let mut file = tokio::fs::File::create(dest)
        .await
        .map_err(|source| CoreError::Io {
            path: dest.to_path_buf(),
            source,
        })?;

    let mut downloaded: u64 = 0;
    let mut last_reported: u64 = 0;

    loop {
        let chunk = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(CoreError::Cancelled),
            res = resp.chunk() => res.map_err(|err| CoreError::DownloadFailed {
                url: url.to_owned(),
                path: dest.to_path_buf(),
                detail: format!("stream read error: {err}"),
            })?,
        };
        let Some(bytes) = chunk else {
            break;
        };
        file.write_all(&bytes)
            .await
            .map_err(|source| CoreError::Io {
                path: dest.to_path_buf(),
                source,
            })?;
        downloaded = downloaded.saturating_add(bytes.len() as u64);

        if let Some(cb) = progress
            && downloaded.saturating_sub(last_reported) >= 256 * 1024
        {
            last_reported = downloaded;
            let frac = if total_bytes > 0 {
                (downloaded as f32 / total_bytes as f32).clamp(0.0, 1.0)
            } else {
                0.5
            };
            cb(JavaInstallProgress {
                phase: JavaInstallPhase::Downloading,
                completed_files: 0,
                total_files: 1,
                downloaded_bytes: downloaded,
                total_bytes,
                fraction: 0.05 + frac * 0.85,
            });
        }
    }

    file.flush().await.map_err(|source| CoreError::Io {
        path: dest.to_path_buf(),
        source,
    })?;
    Ok(())
}

/// 返回托管运行时默认目录（用于测试与外部路径拼装）。
pub fn managed_runtime_dir(
    runtimes_dir: &Path,
    major_version: u32,
    source: JavaRuntimeSource,
) -> PathBuf {
    runtimes_dir.join(format!("java-{major_version}-{}", source.slug()))
}
