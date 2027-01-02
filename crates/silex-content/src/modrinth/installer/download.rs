//! 流式远程文件下载、HTTP `Range` 断点续传、低速假死检测与 SHA-512 / SHA-1 / 字节大小联合校验。

mod stream;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use reqwest::StatusCode;
use reqwest::header::{CONTENT_RANGE, RANGE};
use silex_core::CoreError;
use silex_core::net::{
    AdaptiveConcurrency, MirrorProvider, ResourceKind as NetResourceKind, StallGuardConfig,
    parse_content_range_start,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::{ContentError, Result};
use crate::modrinth::installer::ModrinthInstaller;
use crate::modrinth::installer::download::stream::{
    StreamBodyContext, StreamBodyOutcome, cleanup_part_file, stream_response_body,
    verify_downloaded_part,
};
use crate::modrinth::model::VersionFile;
use crate::store::{IndexedBlob, ResourceKind, remove_file_forcing_writable, validate_file_name};

/// 单个内容下载临时目录名（位于 `resources/blobs/.tmp` 下）。
const TEMP_SUBDIR: &str = ".tmp";

/// Modrinth 单文件下载默认最大重试轮数（含首轮共最多 3 轮）。
const DEFAULT_MODRINTH_DOWNLOAD_RETRIES: usize = 2;

/// Modrinth 单文件下载指数退避初始等待时长。
const DEFAULT_MODRINTH_INITIAL_BACKOFF: Duration = Duration::from_millis(250);

/// Modrinth 单文件下载指数退避最大等待时长。
const DEFAULT_MODRINTH_MAX_BACKOFF: Duration = Duration::from_secs(5);

/// 单文件下载的预期完整性约束。
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ExpectedDownload<'a> {
    /// 可选预期小写十六进制 SHA-512。
    pub(crate) sha512: Option<&'a str>,
    /// 可选预期小写十六进制 SHA-1。
    pub(crate) sha1: Option<&'a str>,
    /// 可选预期文件字节数。
    pub(crate) size: Option<u64>,
}

/// 单文件多候选下载重试与指数退避策略。
#[derive(Debug, Clone, Copy)]
pub(crate) struct DownloadRetryPolicy {
    /// 首次失败后的最大额外重试轮数。
    pub(crate) max_retries: usize,
    /// 指数退避初始等待时长。
    pub(crate) initial_backoff: Duration,
    /// 指数退避等待上限。
    pub(crate) max_backoff: Duration,
}

/// 多候选流式下载与断点续传请求参数。
pub(crate) struct CandidateDownloadRequest<'a> {
    /// 共享 HTTP 客户端。
    pub(crate) client: &'a reqwest::Client,
    /// 原始官方或整合包声明的下载 URL 列表。
    pub(crate) source_urls: &'a [String],
    /// `.part` 临时文件目录。
    pub(crate) temp_dir: &'a Path,
    /// 预期完整性校验约束。
    pub(crate) expected: ExpectedDownload<'a>,
    /// 可选镜像路由器（用于每轮展开候选地址并回传健康度）。
    pub(crate) mirror: Option<&'a dyn MirrorProvider>,
    /// 可选 AIMD 自适应并发控制器（用于拥塞反馈与成功恢复）。
    pub(crate) adaptive: Option<&'a AdaptiveConcurrency>,
    /// 重试与退避策略。
    pub(crate) retry: DownloadRetryPolicy,
    /// 低速假死检测配置。
    pub(crate) stall_config: StallGuardConfig,
    /// 取消令牌。
    pub(crate) cancel: &'a CancellationToken,
    /// 可选实时字节进度回调 `(已写入总字节数, 预期总字节数)`。
    pub(crate) on_progress: Option<&'a (dyn Fn(u64, Option<u64>) + Send + Sync)>,
}

/// 单次候选源尝试失败的语义分类，决定重试、镜像健康上报与 AIMD 拥塞反馈。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FailureKind {
    /// 传输断流、低速假死、HTTP 408 / 5xx 等网络或节点拥塞故障。
    Congestion,
    /// HTTP 429 限流故障。
    RateLimited,
    /// HTTP 416 Range 失效（仅清理 `.part` 后重试，不触发镜像熔断与拥塞退避）。
    RangeNotSatisfiable,
    /// 哈希或文件大小校验不匹配（已清理 `.part` 并重置偏移，可重试且上报节点故障）。
    IntegrityMismatch,
    /// HTTP 404 未命中（单文件未同步，不触发镜像熔断，不重试同一源）。
    NotFound,
    /// 其他不可重试的客户端或 URL 配置错误。
    NonRetryable,
}

impl FailureKind {
    /// 是否允许进入下一轮重试。
    fn is_retryable(self) -> bool {
        matches!(
            self,
            Self::Congestion
                | Self::RateLimited
                | Self::RangeNotSatisfiable
                | Self::IntegrityMismatch
        )
    }

    /// 若应向镜像路由器上报故障，返回 `Some(is_rate_limited)`；否则返回 `None`。
    fn mirror_failure_report(self) -> Option<bool> {
        match self {
            Self::RateLimited => Some(true),
            Self::Congestion | Self::IntegrityMismatch => Some(false),
            Self::RangeNotSatisfiable | Self::NotFound | Self::NonRetryable => None,
        }
    }

    /// 是否应向 AIMD 控制器上报网络拥塞。
    fn is_congestion(self) -> bool {
        matches!(self, Self::Congestion | Self::RateLimited)
    }
}

/// 单次候选源流式下载尝试结果。
enum AttemptOutcome {
    /// 下载并校验成功，附带响应首字节延迟（TTFB）。
    Success { ttfb: Duration },
    /// 已被外部取消令牌中断。
    Cancelled,
    /// 本地文件系统 I/O 失败，立即中止且不重试、不上报镜像故障。
    LocalIo(ContentError),
    /// 远程请求、流传输或完整性校验失败。
    Failed {
        err: ContentError,
        next_offset: u64,
        kind: FailureKind,
    },
}

impl ModrinthInstaller {
    /// 下载单个 [`VersionFile`] 至全局 `resources/blobs/` 并登记索引（已存在同 SHA-512 则秒跳过）。
    pub(crate) async fn download_file_to_blob(
        &self,
        file: &VersionFile,
        hint_kind: ResourceKind,
        modrinth: Option<(&str, &str)>,
        cancel: CancellationToken,
    ) -> Result<(IndexedBlob, bool)> {
        self.download_file_to_blob_with_progress(file, hint_kind, modrinth, &cancel, None)
            .await
    }

    pub(super) async fn download_file_to_blob_with_progress(
        &self,
        file: &VersionFile,
        hint_kind: ResourceKind,
        modrinth: Option<(&str, &str)>,
        cancel: &CancellationToken,
        on_progress: Option<&(dyn Fn(u64, Option<u64>) + Send + Sync)>,
    ) -> Result<(IndexedBlob, bool)> {
        validate_file_name(&file.filename)?;
        let expected_sha512 = file.hashes.sha512.trim().to_ascii_lowercase();
        let expected_sha1 = file.hashes.sha1.trim().to_ascii_lowercase();

        if !expected_sha512.is_empty() {
            let resources = self.resources.clone();
            let sha512_query = expected_sha512.clone();
            let modrinth_owned = modrinth.map(|(pid, vid)| (pid.to_owned(), vid.to_owned()));
            let existing = tokio::task::spawn_blocking(move || -> Result<Option<IndexedBlob>> {
                if let Some(existing) = resources.index().get_blob_by_sha512(&sha512_query)?
                    && resources.blobs().contains(&existing.hashes.sha256)?
                {
                    if let Some((pid, vid)) = modrinth_owned {
                        resources.index().update_modrinth_cache(
                            &existing.hashes.sha256,
                            Some(&pid),
                            Some(&vid),
                        )?;
                        let refreshed = resources
                            .index()
                            .get_blob_by_sha256(&existing.hashes.sha256)?
                            .unwrap_or(existing);
                        return Ok(Some(refreshed));
                    }
                    return Ok(Some(existing));
                }
                Ok(None)
            })
            .await
            .map_err(|err| ContentError::InvalidMetadata {
                detail: format!("blocking blob lookup task failed: {err}"),
            })??;
            if let Some(indexed) = existing {
                return Ok((indexed, true));
            }
        }

        let temp_dir = self.resources.blobs().blobs_dir().join(TEMP_SUBDIR);
        let expected = ExpectedDownload {
            sha512: (!expected_sha512.is_empty()).then_some(expected_sha512.as_str()),
            sha1: (!expected_sha1.is_empty()).then_some(expected_sha1.as_str()),
            size: (file.size > 0).then_some(file.size),
        };
        let source_urls = std::slice::from_ref(&file.url);
        let temp_path = download_candidates_to_temp_verified(CandidateDownloadRequest {
            client: self.client.http_client(),
            source_urls,
            temp_dir: &temp_dir,
            expected,
            mirror: self.client.mirror_provider().map(AsRef::as_ref),
            adaptive: None,
            retry: DownloadRetryPolicy {
                max_retries: DEFAULT_MODRINTH_DOWNLOAD_RETRIES,
                initial_backoff: DEFAULT_MODRINTH_INITIAL_BACKOFF,
                max_backoff: DEFAULT_MODRINTH_MAX_BACKOFF,
            },
            stall_config: StallGuardConfig::default(),
            cancel,
            on_progress,
        })
        .await?;

        let resources = self.resources.clone();
        let file_name = file.filename.clone();
        let modrinth_owned = modrinth.map(|(pid, vid)| (pid.to_owned(), vid.to_owned()));
        tokio::task::spawn_blocking(move || -> Result<(IndexedBlob, bool)> {
            let stored_res = resources.blobs().put_file(&temp_path);
            drop(remove_file_forcing_writable(&temp_path));
            let stored = stored_res?;

            let modrinth_ref = modrinth_owned
                .as_ref()
                .map(|(pid, vid)| (pid.as_str(), vid.as_str()));
            let indexed = resources.register_stored_blob(
                &stored,
                Path::new(&file_name),
                Some(hint_kind),
                modrinth_ref,
            )?;
            Ok((indexed, stored.deduplicated))
        })
        .await
        .map_err(|err| ContentError::InvalidMetadata {
            detail: format!("blocking blob registration task failed: {err}"),
        })?
    }
}

/// 在单文件多轮重试与多候选源回退周期内复用同一个 `.part` 临时文件，
/// 支持 HTTP `Range` 断点续传、低速假死检测、镜像健康上报与完整性联合校验。
///
/// 全部候选/轮次失败或取消时会自动彻底清理 `.part` 临时文件。
pub(crate) async fn download_candidates_to_temp_verified(
    req: CandidateDownloadRequest<'_>,
) -> Result<PathBuf> {
    if req.cancel.is_cancelled() {
        return Err(ContentError::Core(CoreError::Cancelled));
    }
    if req.source_urls.is_empty() {
        return Err(ContentError::ModrinthApi {
            status: None,
            url: String::new(),
            detail: "no download candidates available".to_owned(),
        });
    }

    tokio::fs::create_dir_all(req.temp_dir)
        .await
        .map_err(|source| ContentError::Io {
            path: req.temp_dir.to_path_buf(),
            source,
        })?;
    let temp_path = req.temp_dir.join(format!("{}.part", Uuid::new_v4()));

    let outcome = run_candidate_download_loop(&req, &temp_path).await;
    if outcome.is_err() {
        cleanup_part_file(&temp_path).await;
    }
    outcome.map(|()| temp_path)
}

/// 单个候选源的最近失败诊断记录。
struct CandidateFailure {
    url: String,
    host: String,
    summary: String,
}

/// 执行多轮指数退避与多候选源回退循环，跨尝试复用 `temp_path` 与 `resume_offset`。
async fn run_candidate_download_loop(
    req: &CandidateDownloadRequest<'_>,
    temp_path: &Path,
) -> Result<()> {
    let mut resume_offset = 0u64;
    let mut last_err: Option<ContentError> = None;
    let mut candidate_failures: Vec<CandidateFailure> = Vec::new();

    for attempt in 0..=req.retry.max_retries {
        if attempt > 0 {
            let delay = retry_backoff_delay(req.retry, attempt);
            tokio::select! {
                biased;
                () = req.cancel.cancelled() => return Err(ContentError::Core(CoreError::Cancelled)),
                () = tokio::time::sleep(delay) => {}
            }
        }

        let candidates = resolve_cdn_candidates(req.source_urls, req.mirror);
        let mut saw_retryable = false;

        for candidate in &candidates {
            if req.cancel.is_cancelled() {
                return Err(ContentError::Core(CoreError::Cancelled));
            }

            let parsed_url = match parse_http_url(candidate) {
                Ok(parsed) => parsed,
                Err(err) => {
                    record_candidate_failure(&mut candidate_failures, candidate, &err);
                    last_err = Some(err);
                    continue;
                }
            };

            match attempt_stream_to_part(req, parsed_url, temp_path, resume_offset).await {
                AttemptOutcome::Success { ttfb } => {
                    if let Some(mirror) = req.mirror {
                        mirror.report_success(candidate, ttfb);
                    }
                    if let Some(adaptive) = req.adaptive {
                        adaptive.record_success();
                    }
                    return Ok(());
                }
                AttemptOutcome::Cancelled => {
                    return Err(ContentError::Core(CoreError::Cancelled));
                }
                AttemptOutcome::LocalIo(err) => {
                    return Err(err);
                }
                AttemptOutcome::Failed {
                    err,
                    next_offset,
                    kind,
                } => {
                    resume_offset = next_offset;
                    if let Some(is_rate_limited) = kind.mirror_failure_report()
                        && let Some(mirror) = req.mirror
                    {
                        mirror.report_failure(candidate, is_rate_limited);
                    }
                    if kind.is_congestion()
                        && let Some(adaptive) = req.adaptive
                    {
                        adaptive.record_congestion();
                    }
                    if kind.is_retryable() {
                        saw_retryable = true;
                    }
                    tracing::warn!(
                        %err,
                        url = %candidate,
                        resume_offset,
                        attempt,
                        "社区 CDN 单次下载尝试失败"
                    );
                    record_candidate_failure(&mut candidate_failures, candidate, &err);
                    last_err = Some(err);
                }
            }
        }

        if !saw_retryable {
            break;
        }
    }

    Err(build_final_download_error(
        last_err,
        &candidate_failures,
        req.source_urls.first().map_or("", String::as_str),
    ))
}

/// 针对单个候选 URL 发起 HTTP 请求（按需携带 `Range`），流式写入 `.part` 并校验完整性。
async fn attempt_stream_to_part(
    req: &CandidateDownloadRequest<'_>,
    url: url::Url,
    temp_path: &Path,
    resume_offset: u64,
) -> AttemptOutcome {
    let started = Instant::now();
    let mut http_req = req.client.get(url.as_str());
    if resume_offset > 0 {
        http_req = http_req.header(RANGE, format!("bytes={resume_offset}-"));
    }

    let response = tokio::select! {
        biased;
        () = req.cancel.cancelled() => return AttemptOutcome::Cancelled,
        resp = http_req.send() => match resp {
            Ok(resp) => resp,
            Err(err) => {
                return AttemptOutcome::Failed {
                    err: ContentError::ModrinthApi {
                        status: err.status().map(|s| s.as_u16()),
                        url: url.to_string(),
                        detail: err.to_string(),
                    },
                    next_offset: resume_offset,
                    kind: FailureKind::Congestion,
                };
            }
        }
    };
    let ttfb = started.elapsed();
    let status = response.status();

    if status == StatusCode::RANGE_NOT_SATISFIABLE {
        cleanup_part_file(temp_path).await;
        return AttemptOutcome::Failed {
            err: ContentError::ModrinthApi {
                status: Some(status.as_u16()),
                url: url.to_string(),
                detail: format!("download failed with status {status}"),
            },
            next_offset: 0,
            kind: FailureKind::RangeNotSatisfiable,
        };
    }

    if !status.is_success() {
        return AttemptOutcome::Failed {
            err: ContentError::ModrinthApi {
                status: Some(status.as_u16()),
                url: url.to_string(),
                detail: format!("download failed with status {status}"),
            },
            next_offset: resume_offset,
            kind: classify_http_status_failure(status),
        };
    }

    let initial_offset = match resolve_write_offset(&response, status, resume_offset) {
        Ok(offset) => offset,
        Err(detail) => {
            cleanup_part_file(temp_path).await;
            return AttemptOutcome::Failed {
                err: ContentError::ModrinthApi {
                    status: Some(status.as_u16()),
                    url: url.to_string(),
                    detail,
                },
                next_offset: 0,
                kind: FailureKind::Congestion,
            };
        }
    };

    let total_size = req.expected.size.or_else(|| {
        response
            .content_length()
            .map(|len| initial_offset.saturating_add(len))
    });

    let stream_outcome = stream_response_body(
        response,
        StreamBodyContext {
            url: url.as_str(),
            temp_path,
            initial_offset,
            total_size,
            stall_config: req.stall_config,
            cancel: req.cancel,
            on_progress: req.on_progress,
        },
    )
    .await;

    let (written, stream_sha1, stream_sha512) = match stream_outcome {
        StreamBodyOutcome::Completed {
            written,
            sha1,
            sha512,
        } => (written, sha1, sha512),
        StreamBodyOutcome::Cancelled => return AttemptOutcome::Cancelled,
        StreamBodyOutcome::LocalIo(err) => return AttemptOutcome::LocalIo(err),
        StreamBodyOutcome::Interrupted { err, next_offset } => {
            return AttemptOutcome::Failed {
                err,
                next_offset,
                kind: FailureKind::Congestion,
            };
        }
    };

    match verify_downloaded_part(
        temp_path,
        initial_offset,
        written,
        stream_sha512,
        stream_sha1,
        req.expected,
    )
    .await
    {
        Ok(()) => AttemptOutcome::Success { ttfb },
        Err(err @ ContentError::Io { .. }) => AttemptOutcome::LocalIo(err),
        Err(err) => {
            cleanup_part_file(temp_path).await;
            AttemptOutcome::Failed {
                err,
                next_offset: 0,
                kind: FailureKind::IntegrityMismatch,
            }
        }
    }
}

/// 根据响应状态码与 `Content-Range` 头决定本次写入是追加续传还是从 0 截断重写。
fn resolve_write_offset(
    response: &reqwest::Response,
    status: StatusCode,
    resume_offset: u64,
) -> std::result::Result<u64, String> {
    if status == StatusCode::PARTIAL_CONTENT {
        let range_start = response
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|value| value.to_str().ok())
            .and_then(parse_content_range_start);
        if resume_offset > 0 && range_start == Some(resume_offset) {
            return Ok(resume_offset);
        }
        if range_start == Some(0) {
            return Ok(0);
        }
        return Err(format!(
            "unexpected Content-Range start {range_start:?} for requested offset {resume_offset}"
        ));
    }
    Ok(0)
}

/// 经由 `MirrorProvider` 展开并去重社区 CDN 候选下载 URL 列表。
fn resolve_cdn_candidates(
    source_urls: &[String],
    mirror: Option<&dyn MirrorProvider>,
) -> Vec<String> {
    let mut out = Vec::with_capacity(source_urls.len());
    let mut seen = HashSet::with_capacity(source_urls.len());
    for raw in source_urls {
        let resolved = mirror
            .and_then(|m| {
                m.resolve_candidates(NetResourceKind::CommunityCdn, raw)
                    .ok()
            })
            .filter(|list| !list.is_empty())
            .unwrap_or_else(|| vec![raw.clone()]);
        for candidate in resolved {
            if seen.insert(candidate.clone()) {
                out.push(candidate);
            }
        }
    }
    out
}

/// 校验候选下载 URL 必须为合法的 `http` / `https` 地址。
fn parse_http_url(url: &str) -> Result<url::Url> {
    let parsed = url::Url::parse(url).map_err(|err| ContentError::ModrinthApi {
        status: None,
        url: url.to_owned(),
        detail: format!("invalid download url: {err}"),
    })?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(ContentError::ModrinthApi {
            status: None,
            url: url.to_owned(),
            detail: format!("unsupported download url scheme '{}'", parsed.scheme()),
        });
    }
    Ok(parsed)
}

/// 按 HTTP 非成功状态码分类故障类型（404/416 不触发镜像熔断）。
fn classify_http_status_failure(status: StatusCode) -> FailureKind {
    match status.as_u16() {
        404 => FailureKind::NotFound,
        416 => FailureKind::RangeNotSatisfiable,
        429 => FailureKind::RateLimited,
        408 | 500..=599 => FailureKind::Congestion,
        _ => FailureKind::NonRetryable,
    }
}

/// 计算指定重试轮次的指数退避等待时长。
fn retry_backoff_delay(policy: DownloadRetryPolicy, attempt: usize) -> Duration {
    let factor = 1u32 << (attempt - 1).min(16);
    policy
        .initial_backoff
        .saturating_mul(factor)
        .min(policy.max_backoff)
}

/// 记录每个候选源最近一次失败摘要（同一 URL 去重覆写），避免多源回退时吞掉镜像报错。
fn record_candidate_failure(
    failures: &mut Vec<CandidateFailure>,
    candidate_url: &str,
    err: &ContentError,
) {
    let summary = short_error_summary(err);
    if let Some(existing) = failures.iter_mut().find(|item| item.url == candidate_url) {
        existing.summary = summary;
    } else {
        failures.push(CandidateFailure {
            url: candidate_url.to_owned(),
            host: candidate_host_label(candidate_url),
            summary,
        });
    }
}

/// 提取候选 URL 的主机名标签（用于多源错误汇总展示）。
fn candidate_host_label(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|parsed| {
            parsed.host_str().map(|host| match parsed.port() {
                Some(port) => format!("{host}:{port}"),
                None => host.to_owned(),
            })
        })
        .unwrap_or_else(|| url.to_owned())
}

/// 若多个候选源位于同一主机（如本地测试或同域不同路径），附加路径以区分来源。
fn candidate_display_label(item: &CandidateFailure, distinct_hosts: bool) -> String {
    if distinct_hosts {
        return item.host.clone();
    }
    url::Url::parse(&item.url)
        .ok()
        .map(|parsed| format!("{}{}", item.host, parsed.path()))
        .unwrap_or_else(|| item.url.clone())
}

/// 生成精炼的单错误诊断摘要（用于多候选汇总与整合包失败列表展示）。
pub(crate) fn short_error_summary(err: &ContentError) -> String {
    match err {
        ContentError::ModrinthApi {
            status: Some(code),
            detail,
            ..
        } => {
            if detail.starts_with("download failed with status ") {
                format!("HTTP {code}")
            } else {
                detail.clone()
            }
        }
        ContentError::ModrinthApi {
            status: None,
            detail,
            ..
        }
        | ContentError::InvalidMetadata { detail }
        | ContentError::Modpack { detail } => detail.clone(),
        ContentError::Core(CoreError::HashMismatch { .. }) => "hash mismatch".to_owned(),
        _ => err.to_string(),
    }
}

/// 合成最终下载错误：若尝试过多个候选源且全部失败，将各源失败摘要拼接到最终错误详情中。
fn build_final_download_error(
    last_err: Option<ContentError>,
    candidate_failures: &[CandidateFailure],
    fallback_url: &str,
) -> ContentError {
    let Some(err) = last_err else {
        return ContentError::ModrinthApi {
            status: None,
            url: fallback_url.to_owned(),
            detail: "no download candidates available".to_owned(),
        };
    };

    if candidate_failures.len() <= 1 {
        return err;
    }

    let unique_hosts: HashSet<&str> = candidate_failures
        .iter()
        .map(|item| item.host.as_str())
        .collect();
    let distinct_hosts = unique_hosts.len() == candidate_failures.len();
    let combined = candidate_failures
        .iter()
        .map(|item| {
            format!(
                "{}: {}",
                candidate_display_label(item, distinct_hosts),
                item.summary
            )
        })
        .collect::<Vec<_>>()
        .join("; ");

    match err {
        ContentError::ModrinthApi { status, url, .. } => ContentError::ModrinthApi {
            status,
            url,
            detail: combined,
        },
        ContentError::Modpack { .. } => ContentError::Modpack { detail: combined },
        // 保留强类型错误变体（如 HashMismatch / Io）不破坏调用方匹配契约
        other => other,
    }
}
