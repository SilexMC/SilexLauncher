//! Modrinth `required` 传递前置依赖递归解析器（防环、去重、限深）。

use std::collections::HashSet;

use tokio_util::sync::CancellationToken;

use crate::error::{ContentError, Result};
use crate::modrinth::client::ModrinthClient;
use crate::modrinth::installer::types::ModrinthInstallOptions;
use crate::modrinth::model::{DependencyType, ListVersionsQuery, ProjectVersion, VersionType};

/// 最大递归依赖深度，防止异常深层依赖链耗尽调用栈或触发过多请求。
const MAX_DEPENDENCY_DEPTH: usize = 16;

/// 单次依赖解析允许的最大节点总数。
const MAX_DEPENDENCY_NODES: usize = 128;

/// 内部依赖解析结果（不重复克隆根版本对象）。
pub(super) struct ResolvedDependencies {
    pub(super) dependencies: Vec<ProjectVersion>,
    pub(super) skipped_existing_projects: Vec<String>,
}

/// 递归解析指定版本的 `required` 前置依赖。
///
/// 使用显式 `visiting` 栈拦截直接/间接循环依赖，同时正确处理菱形共享依赖不重复安装。
pub(super) async fn resolve_required_dependencies(
    client: &ModrinthClient,
    root: &ProjectVersion,
    existing_projects: &HashSet<String>,
    options: &ModrinthInstallOptions,
    cancel: &CancellationToken,
) -> Result<ResolvedDependencies> {
    if !options.resolve_required_dependencies {
        return Ok(ResolvedDependencies {
            dependencies: Vec::new(),
            skipped_existing_projects: Vec::new(),
        });
    }

    let mut state = ResolverState {
        visiting: HashSet::new(),
        resolved_projects: HashSet::new(),
        skipped_list: Vec::new(),
        ordered_deps: Vec::new(),
    };

    if !root.project_id.trim().is_empty() {
        state.visiting.insert(root.project_id.clone());
    }

    let visit_ctx = DependencyVisitCtx {
        client,
        existing_projects,
        options,
        cancel,
    };

    for dep in &root.dependencies {
        if dep.dependency_type != DependencyType::Required {
            continue;
        }
        visit_dependency(&visit_ctx, dep, 1, &mut state).await?;
    }

    Ok(ResolvedDependencies {
        dependencies: state.ordered_deps,
        skipped_existing_projects: state.skipped_list,
    })
}

struct ResolverState {
    visiting: HashSet<String>,
    resolved_projects: HashSet<String>,
    skipped_list: Vec<String>,
    ordered_deps: Vec<ProjectVersion>,
}

struct DependencyVisitCtx<'a> {
    client: &'a ModrinthClient,
    existing_projects: &'a HashSet<String>,
    options: &'a ModrinthInstallOptions,
    cancel: &'a CancellationToken,
}

async fn visit_dependency(
    ctx: &DependencyVisitCtx<'_>,
    dep: &crate::modrinth::model::VersionDependency,
    depth: usize,
    state: &mut ResolverState,
) -> Result<()> {
    let DependencyVisitCtx {
        client,
        existing_projects,
        options,
        cancel,
    } = *ctx;
    if cancel.is_cancelled() {
        return Err(ContentError::Core(silex_core::CoreError::Cancelled));
    }
    if depth > MAX_DEPENDENCY_DEPTH {
        return Err(ContentError::DependencyResolution {
            detail: format!("dependency depth exceeded limit ({MAX_DEPENDENCY_DEPTH})"),
        });
    }
    if state.ordered_deps.len() >= MAX_DEPENDENCY_NODES {
        return Err(ContentError::DependencyResolution {
            detail: format!("dependency node count exceeded limit ({MAX_DEPENDENCY_NODES})"),
        });
    }

    let hint_project = dep
        .project_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if let Some(pid) = hint_project {
        if state.visiting.contains(pid) {
            return Err(ContentError::DependencyResolution {
                detail: format!("circular dependency detected involving project '{pid}'"),
            });
        }
        if state.resolved_projects.contains(pid) {
            return Ok(());
        }
        if existing_projects.contains(pid) {
            if !state.skipped_list.iter().any(|s| s == pid) {
                state.skipped_list.push(pid.to_owned());
            }
            return Ok(());
        }
    }

    let version = resolve_dependency_version(client, dep, options, cancel).await?;
    let pid = version.project_id.trim();
    if pid.is_empty() {
        return Err(ContentError::DependencyResolution {
            detail: format!("dependency version '{}' has empty project_id", version.id),
        });
    }

    if state.visiting.contains(pid) {
        return Err(ContentError::DependencyResolution {
            detail: format!("circular dependency detected involving project '{pid}'"),
        });
    }
    if state.resolved_projects.contains(pid) {
        return Ok(());
    }
    if existing_projects.contains(pid) {
        if !state.skipped_list.iter().any(|s| s == pid) {
            state.skipped_list.push(pid.to_owned());
        }
        return Ok(());
    }

    state.visiting.insert(pid.to_owned());
    for child in &version.dependencies {
        if child.dependency_type != DependencyType::Required {
            continue;
        }
        let child_res = Box::pin(visit_dependency(ctx, child, depth + 1, state)).await;
        if let Err(err) = child_res {
            state.visiting.remove(version.project_id.trim());
            return Err(err);
        }
    }
    if let Some(owned_pid) = state.visiting.take(version.project_id.trim()) {
        state.resolved_projects.insert(owned_pid);
    }
    state.ordered_deps.push(version);
    Ok(())
}

/// 根据依赖项解析具体版本：优先精确 `version_id`，否则按版本/加载器筛选最新版本。
async fn resolve_dependency_version(
    client: &ModrinthClient,
    dep: &crate::modrinth::model::VersionDependency,
    options: &ModrinthInstallOptions,
    cancel: &CancellationToken,
) -> Result<ProjectVersion> {
    if let Some(vid) = dep
        .version_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return client.get_version(vid, cancel).await;
    }

    let pid = dep
        .project_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ContentError::DependencyResolution {
            detail: "required dependency has neither version_id nor project_id".to_owned(),
        })?;

    let filter = ListVersionsQuery {
        loaders: options.loader.iter().cloned().collect(),
        game_versions: options.game_version.iter().cloned().collect(),
        featured: None,
        include_changelog: Some(false),
    };
    let candidates = client
        .list_project_versions_ref(pid, &filter, cancel)
        .await?;

    select_best_version(candidates).ok_or_else(|| ContentError::DependencyResolution {
        detail: format!("no compatible version found for required dependency '{pid}'"),
    })
}

/// 优先选择稳定正式版（`Release > Beta > Alpha > Unknown`），同通道保留 API 返回的靠前项。
fn select_best_version(mut candidates: Vec<ProjectVersion>) -> Option<ProjectVersion> {
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by_key(|v| match v.version_type {
        VersionType::Release => 0u8,
        VersionType::Beta => 1u8,
        VersionType::Alpha => 2u8,
        VersionType::Unknown => 3u8,
    });
    candidates.into_iter().next()
}
