//! 托管 Java 运行时安装编排、源优先级解析与进度模型。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::{CoreError, Result};
use crate::java::model::{JavaArch, JavaInstallation};
use crate::java::runtime::adoptium::{AdoptiumDownloadRequest, download_adoptium_runtime};
use crate::java::runtime::archive::promote_staging_dir;
use crate::java::runtime::mojang::{current_mojang_platform_key, download_mojang_runtime};
use crate::java::runtime::scan::find_java_executable_in_dir;
use crate::java::runtime::zulu::download_zulu_runtime;
use crate::java::version::inspect_java_executable;
use crate::net::mirror::MirrorProvider;
use crate::net::policy::MirrorPolicy;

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

/// 托管 Java 运行时安装请求参数。
pub struct ManagedJavaInstallRequest<'a> {
    /// 目标 Java 主版本号（如 `8` / `17` / `21`）。
    pub major_version: u32,
    /// 首选下载源策略。
    pub source: JavaRuntimeSource,
    /// 托管运行时根目录（`<silex_root>/shared/runtimes`）。
    pub runtimes_dir: &'a Path,
    /// 复用的 HTTP 客户端。
    pub client: &'a reqwest::Client,
    /// 镜像源提供器。
    pub mirror: Arc<dyn MirrorProvider>,
    /// 镜像回退策略。
    pub mirror_policy: &'a MirrorPolicy,
    /// 外部取消令牌。
    pub cancel: CancellationToken,
    /// 可选安装进度回调。
    pub progress: Option<JavaProgressCallback>,
}

/// 下载并安装指定主版本的托管 Java 运行时至 `runtimes_dir`（`<silex_root>/shared/runtimes`）。
///
/// 全程在独立 `.staging` 目录中下载解压，验收通过后再原子切换至最终目录；
/// 若中途取消或失败，自动清理临时文件与目录，不留脏数据。
pub async fn install_managed_java(
    request: ManagedJavaInstallRequest<'_>,
) -> Result<JavaInstallation> {
    let ManagedJavaInstallRequest {
        major_version,
        source,
        runtimes_dir,
        client,
        mirror,
        mirror_policy,
        cancel,
        progress,
    } = request;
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

        let attempt = run_single_source(SingleSourceAttempt {
            major_version,
            source: candidate,
            staging_dir: &staging_dir,
            archive_path: &archive_path,
            client,
            mirror: Arc::clone(&mirror),
            mirror_policy,
            cancel: cancel.clone(),
            progress: progress.as_ref().map(Arc::clone),
        })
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

                let verified = tokio::task::spawn_blocking(move || -> Result<JavaInstallation> {
                    let result = (|| -> Result<JavaInstallation> {
                        promote_staging_dir(&staging_dir, &final_dir)?;
                        let exec = find_java_executable_in_dir(&final_dir).ok_or_else(|| {
                            CoreError::InvalidConfig {
                                detail: format!(
                                    "installed Java {major_version} runtime missing java executable in '{}'",
                                    final_dir.display()
                                ),
                            }
                        })?;
                        inspect_java_executable(&exec).ok_or_else(|| CoreError::InvalidConfig {
                            detail: format!(
                                "failed to inspect installed Java {major_version} at '{}'",
                                exec.display()
                            ),
                        })
                    })();
                    if result.is_err() {
                        let _ = std::fs::remove_dir_all(&staging_dir);
                    }
                    result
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

/// 单一候选源下载尝试所需的上下文参数。
struct SingleSourceAttempt<'a> {
    major_version: u32,
    source: JavaRuntimeSource,
    staging_dir: &'a Path,
    archive_path: &'a Path,
    client: &'a reqwest::Client,
    mirror: Arc<dyn MirrorProvider>,
    mirror_policy: &'a MirrorPolicy,
    cancel: CancellationToken,
    progress: Option<JavaProgressCallback>,
}

async fn run_single_source(attempt: SingleSourceAttempt<'_>) -> Result<()> {
    tokio::fs::create_dir_all(attempt.staging_dir)
        .await
        .map_err(|err| CoreError::Io {
            path: attempt.staging_dir.to_path_buf(),
            source: err,
        })?;

    match attempt.source {
        JavaRuntimeSource::Mojang => {
            download_mojang_runtime(
                attempt.major_version,
                attempt.staging_dir,
                attempt.client,
                attempt.mirror,
                attempt.cancel,
                attempt.progress,
            )
            .await
        }
        JavaRuntimeSource::Adoptium => {
            download_adoptium_runtime(AdoptiumDownloadRequest {
                major_version: attempt.major_version,
                staging_dir: attempt.staging_dir,
                archive_path: attempt.archive_path,
                client: attempt.client,
                mirror_policy: attempt.mirror_policy,
                cancel: attempt.cancel,
                progress: attempt.progress,
            })
            .await
        }
        JavaRuntimeSource::AzulZulu => {
            download_zulu_runtime(
                attempt.major_version,
                attempt.staging_dir,
                attempt.archive_path,
                attempt.client,
                attempt.cancel,
                attempt.progress,
            )
            .await
        }
        JavaRuntimeSource::Auto => Err(CoreError::InvalidConfig {
            detail: "Auto source must be resolved before execution".to_owned(),
        }),
    }
}

/// 返回托管运行时默认目录（用于测试与外部路径拼装）。
pub fn managed_runtime_dir(
    runtimes_dir: &Path,
    major_version: u32,
    source: JavaRuntimeSource,
) -> PathBuf {
    runtimes_dir.join(format!("java-{major_version}-{}", source.slug()))
}
