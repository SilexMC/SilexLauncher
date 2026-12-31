//! Minecraft 依赖库（`libraries`）Maven 坐标解析、平台筛选与下载任务映射。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::error::{CoreError, Result};
use crate::minecraft::deps::maven::MavenCoordinate;
use crate::minecraft::rules::{RuleContext, evaluate_rules};
use crate::minecraft::version::{DownloadArtifact, Library};
use crate::net::{DownloadTask, ExpectedHash, ResourceKind};

/// Mojang 官方依赖库 Maven 仓库基址。
pub(crate) const MOJANG_LIBRARIES_BASE_URL: &str = "https://libraries.minecraft.net";

/// 依赖库用途分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryKind {
    /// 普通 JVM Classpath 依赖库。
    Classpath,
    /// 当前平台原生动态库归档（需解压至版本 `natives/` 目录）。
    Native,
}

/// 经过平台规则筛选与路径解析后的单个依赖库项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLibrary {
    /// 原始 Maven 坐标字符串。
    pub name: String,
    /// 相对于 `libraries/` 根目录的 POSIX 路径。
    pub relative_path: String,
    /// 本地完整落盘路径（`<libraries_root>/<relative_path>`）。
    pub local_path: PathBuf,
    /// 依赖库分类（普通 Classpath 或原生 Natives）。
    pub kind: LibraryKind,
    /// 是否应加入 JVM `-cp`（1.19+ 独立 `natives-*` 仍需保留在 Classpath 上）。
    pub on_classpath: bool,
    /// 原生库解压时需跳过的路径前缀列表（通常包含 `META-INF/`）。
    pub extract_exclude: Vec<String>,
    /// 映射生成的下载任务（缺失 `sha1`/`size` 时对应字段保持 `None`）。
    pub download_task: Option<DownloadTask>,
}

/// 按给定 [`RuleContext`] 筛选并解析版本元数据中的全部依赖库与 natives。
pub fn resolve_libraries(
    libraries: &[Library],
    ctx: &RuleContext,
    libraries_root: &Path,
) -> Result<Vec<ResolvedLibrary>> {
    let mut resolved = Vec::new();

    for lib in libraries {
        if !evaluate_rules(&lib.rules, ctx) {
            continue;
        }

        let coord = MavenCoordinate::parse(&lib.name)?;
        let extract_exclude = lib
            .extract
            .as_ref()
            .map(|e| e.exclude.clone())
            .unwrap_or_default();

        if !lib.natives.is_empty() {
            // 部分旧版库同时包含主 Classpath 工件与平台 natives 分类工件，需分别产出。
            if let Some(artifact) = lib.downloads.as_ref().and_then(|d| d.artifact.as_ref()) {
                resolved.push(build_resolved_entry(ResolvedEntryInput {
                    lib,
                    coord: &coord,
                    artifact: Some(artifact),
                    kind: LibraryKind::Classpath,
                    on_classpath: true,
                    extract_exclude: Vec::new(),
                    libraries_root,
                })?);
            }

            if let Some(raw_classifier) = lib.natives.get(ctx.os_name.as_mojang_str()) {
                let classifier =
                    raw_classifier.replace("${arch}", ctx.os_arch.natives_arch_token());
                validate_path_segment(&classifier, "native classifier")?;
                let native_coord = coord.with_classifier(&classifier);
                let classifier_artifact = lib
                    .downloads
                    .as_ref()
                    .and_then(|d| d.classifiers.get(&classifier));

                resolved.push(build_resolved_entry(ResolvedEntryInput {
                    lib,
                    coord: &native_coord,
                    artifact: classifier_artifact,
                    kind: LibraryKind::Native,
                    on_classpath: false,
                    extract_exclude,
                    libraries_root,
                })?);
            }
            continue;
        }

        let kind = if coord.is_native_classifier() {
            LibraryKind::Native
        } else {
            LibraryKind::Classpath
        };
        let artifact = lib.downloads.as_ref().and_then(|d| d.artifact.as_ref());
        let exclude = if kind == LibraryKind::Native {
            extract_exclude
        } else {
            Vec::new()
        };
        // 新版（1.19+）独立 `natives-*` JAR 既需要解压动态库，也需保留在 JVM Classpath 上。
        resolved.push(build_resolved_entry(ResolvedEntryInput {
            lib,
            coord: &coord,
            artifact,
            kind,
            on_classpath: true,
            extract_exclude: exclude,
            libraries_root,
        })?);
    }

    Ok(resolved)
}

/// 从已解析依赖库列表中提取去重后的可执行下载任务（按目标路径去重防并发 `.part` 竞争）。
pub fn extract_library_download_tasks(resolved: &[ResolvedLibrary]) -> Vec<DownloadTask> {
    let mut seen_destinations: BTreeSet<&Path> = BTreeSet::new();
    let mut tasks = Vec::new();
    for item in resolved {
        if let Some(task) = &item.download_task
            && seen_destinations.insert(task.destination.as_path())
        {
            tasks.push(task.clone());
        }
    }
    tasks
}

struct ResolvedEntryInput<'a> {
    lib: &'a Library,
    coord: &'a MavenCoordinate,
    artifact: Option<&'a DownloadArtifact>,
    kind: LibraryKind,
    on_classpath: bool,
    extract_exclude: Vec<String>,
    libraries_root: &'a Path,
}

/// 构造单条 [`ResolvedLibrary`] 及对应的可选 [`DownloadTask`]。
fn build_resolved_entry(input: ResolvedEntryInput<'_>) -> Result<ResolvedLibrary> {
    let ResolvedEntryInput {
        lib,
        coord,
        artifact,
        kind,
        on_classpath,
        extract_exclude,
        libraries_root,
    } = input;
    let relative_path = artifact
        .and_then(|a| a.path.as_deref())
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| coord.relative_path());

    let local_path = join_relative_posix_path(libraries_root, &relative_path)?;
    let download_url = resolve_download_url(lib, artifact, &relative_path);

    let download_task = download_url.map(|url| {
        let mut task = DownloadTask::new(ResourceKind::Library, url, local_path.clone());
        if let Some(size) = artifact.and_then(|a| a.size) {
            task = task.with_size(size);
        }
        if let Some(sha1) = artifact
            .and_then(|a| a.sha1.as_deref())
            .filter(|s| !s.is_empty())
        {
            task = task.with_hash(ExpectedHash::sha1(sha1));
        }
        task
    });

    Ok(ResolvedLibrary {
        name: lib.name.clone(),
        relative_path,
        local_path,
        kind,
        on_classpath,
        extract_exclude,
        download_task,
    })
}

/// 推导依赖库工件的官方下载地址。
fn resolve_download_url(
    lib: &Library,
    artifact: Option<&DownloadArtifact>,
    relative_path: &str,
) -> Option<String> {
    let custom_base = lib
        .url
        .as_deref()
        .map(|base| base.trim_end_matches('/'))
        .filter(|base| !base.is_empty());

    match artifact.and_then(|a| a.url.as_deref()) {
        Some(url) if !url.is_empty() => Some(url.to_owned()),
        Some(_) => custom_base.map(|base| format!("{base}/{relative_path}")),
        None => {
            let base = custom_base.unwrap_or(MOJANG_LIBRARIES_BASE_URL);
            Some(format!("{base}/{relative_path}"))
        }
    }
}

/// 校验单个路径段不包含路径穿越、分隔符、盘符冒号或控制字符。
fn validate_path_segment(segment: &str, label: &str) -> Result<()> {
    if segment.is_empty()
        || segment == "."
        || segment == ".."
        || segment.contains('/')
        || segment.contains('\\')
        || segment.contains(':')
        || segment.contains('\0')
    {
        return Err(CoreError::InvalidMetadata {
            detail: format!("unsafe {label} '{segment}'"),
        });
    }
    Ok(())
}

/// 将 POSIX 风格的相对路径安全校验后拼接到本地根目录，严格拦截路径穿越与绝对路径。
fn join_relative_posix_path(root: &Path, relative_posix: &str) -> Result<PathBuf> {
    if relative_posix.contains('\\') || relative_posix.contains(':') {
        return Err(CoreError::InvalidMetadata {
            detail: format!("unsafe library relative path '{relative_posix}'"),
        });
    }
    crate::sys::fs::join_safe_relative_path(root, relative_posix).map_err(|err| match err {
        CoreError::InvalidConfig { detail } => CoreError::InvalidMetadata { detail },
        other => other,
    })
}
