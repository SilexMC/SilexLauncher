//! 目标实例已安装社区资源快照查询（用于列表页与详情页「已安装」状态检测）。

#[cfg(test)]
#[path = "../../../../tests/unit/community/installed.rs"]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::{App, AsyncApp};
use silex_content::modrinth::{HashAlgorithmKind, ModrinthClient, ProjectVersion};
use silex_content::store::ResourceManager;
use tokio_util::sync::CancellationToken;

use crate::infra::runtime::TokioRuntime;
use crate::state::AppState;

/// 目标实例当前已安装社区资源的轻量索引快照。
#[derive(Debug, Clone, Default)]
pub(crate) struct InstalledResourcesSnapshot {
    /// 快照对应的实例 ID。
    pub(crate) instance_id: Option<String>,
    /// 已安装的 Modrinth 项目 ID 集合。
    pub(crate) project_ids: HashSet<String>,
    /// 已安装的 Modrinth 版本 ID 集合。
    pub(crate) version_ids: HashSet<String>,
    /// 已安装文件的 SHA-256 哈希集合（小写）。
    pub(crate) sha256s: HashSet<String>,
    /// 已安装文件的 SHA-1 哈希集合（小写）。
    pub(crate) sha1s: HashSet<String>,
    /// 已安装文件的 SHA-512 哈希集合（小写）。
    pub(crate) sha512s: HashSet<String>,
}

impl InstalledResourcesSnapshot {
    /// 判断指定 Modrinth 项目 ID 是否已安装于当前目标实例。
    pub(crate) fn is_project_installed(&self, project_id: &str) -> bool {
        !project_id.is_empty() && self.project_ids.contains(project_id)
    }

    /// 判断指定 Modrinth 版本是否已安装于当前目标实例（优先比对版本 ID，回退比对主文件哈希）。
    pub(crate) fn is_version_installed(&self, version: &ProjectVersion) -> bool {
        if !version.id.is_empty() && self.version_ids.contains(&version.id) {
            return true;
        }
        let Some(file) = version.primary_file() else {
            return false;
        };
        let sha1 = file.hashes.sha1.trim().to_ascii_lowercase();
        if !sha1.is_empty() && self.sha1s.contains(&sha1) {
            return true;
        }
        let sha512 = file.hashes.sha512.trim().to_ascii_lowercase();
        !sha512.is_empty() && self.sha512s.contains(&sha512)
    }
}

/// 异步扫描指定实例的已安装资源并更新 `CommunityStoreState.installed_snapshot`。
///
/// 对本地尚未缓存 `modrinth_project_id` 的文件会顺带执行一次尽力而为的 SHA-512 批量反查并回写本地索引，
/// 使手动放入 `mods/` 等目录的资源也能被准确识别为「已安装」。
pub(crate) fn refresh_installed_snapshot(cx: &mut App, instance_id: String) {
    let (config, http_client, mirror, remote_cache, modrinth) = {
        let app = cx.global::<AppState>();
        (
            app.config.clone(),
            app.http_client(),
            app.mirror_provider(),
            app.remote_cache(),
            crate::features::community::CommunityStoreGlobal::entity(cx),
        )
    };
    let layout = config.storage_layout();
    let seq = modrinth.update(cx, |s, cx| {
        s.installed_refresh_seq = s.installed_refresh_seq.wrapping_add(1);
        s.installed_loading = true;
        if s.installed_snapshot.instance_id.as_deref() != Some(instance_id.as_str()) {
            s.installed_snapshot = Arc::new(InstalledResourcesSnapshot {
                instance_id: Some(instance_id.clone()),
                ..InstalledResourcesSnapshot::default()
            });
        }
        cx.notify();
        s.installed_refresh_seq
    });

    let inst_for_bg = instance_id.clone();
    let Some(task) = TokioRuntime::spawn(cx, async move {
        let mgr = ResourceManager::open(layout)?;
        let views = mgr.list_instance_resources(&inst_for_bg, None)?;

        let mut snap = InstalledResourcesSnapshot {
            instance_id: Some(inst_for_bg),
            ..InstalledResourcesSnapshot::default()
        };
        let mut unknown_sha512s = Vec::new();
        let mut sha512_to_sha256: HashMap<String, String> = HashMap::new();

        for view in views {
            let ref_sha256 = view.reference.blob_sha256.trim().to_ascii_lowercase();
            if !ref_sha256.is_empty() {
                snap.sha256s.insert(ref_sha256);
            }
            if let Some(blob) = view.blob {
                let sha1 = blob.hashes.sha1.trim().to_ascii_lowercase();
                if !sha1.is_empty() {
                    snap.sha1s.insert(sha1);
                }
                let sha512 = blob.hashes.sha512.trim().to_ascii_lowercase();
                if !sha512.is_empty() {
                    snap.sha512s.insert(sha512.clone());
                }
                let has_pid = blob
                    .modrinth_project_id
                    .as_deref()
                    .is_some_and(|s| !s.is_empty());
                if let Some(pid) = blob
                    .modrinth_project_id
                    .as_deref()
                    .filter(|s| !s.is_empty())
                {
                    snap.project_ids.insert(pid.to_owned());
                }
                if let Some(vid) = blob
                    .modrinth_version_id
                    .as_deref()
                    .filter(|s| !s.is_empty())
                {
                    snap.version_ids.insert(vid.to_owned());
                }
                if !has_pid && !sha512.is_empty() {
                    sha512_to_sha256.insert(sha512.clone(), blob.hashes.sha256);
                    unknown_sha512s.push(sha512);
                }
            }
        }

        if !unknown_sha512s.is_empty() {
            let query_sha512s = if let Some(cache) = remote_cache.clone() {
                let candidates = unknown_sha512s;
                tokio::task::spawn_blocking(move || {
                    candidates
                        .into_iter()
                        .filter(|hash| !cache.is_hash_miss("sha512", hash).unwrap_or(false))
                        .collect::<Vec<_>>()
                })
                .await
                .unwrap_or_default()
            } else {
                unknown_sha512s
            };

            if !query_sha512s.is_empty() {
                let api = ModrinthClient::new(http_client).with_mirror_provider(mirror);
                if let Ok(found) = api
                    .get_versions_by_hashes(
                        &query_sha512s,
                        HashAlgorithmKind::Sha512,
                        CancellationToken::new(),
                    )
                    .await
                {
                    let mut matched_hashes = HashSet::with_capacity(found.len());
                    for (sha512, ver) in found {
                        let lower = sha512.to_ascii_lowercase();
                        matched_hashes.insert(lower.clone());
                        if !ver.project_id.is_empty() {
                            snap.project_ids.insert(ver.project_id.clone());
                        }
                        if !ver.id.is_empty() {
                            snap.version_ids.insert(ver.id.clone());
                        }
                        if let Some(sha256) = sha512_to_sha256.get(&lower) {
                            let _ = mgr.index().update_modrinth_cache(
                                sha256,
                                Some(&ver.project_id),
                                Some(&ver.id),
                            );
                        }
                    }

                    let missed_hashes: Vec<String> = query_sha512s
                        .into_iter()
                        .filter(|h| !matched_hashes.contains(&h.to_ascii_lowercase()))
                        .collect();
                    if !missed_hashes.is_empty()
                        && let Some(cache) = remote_cache.clone()
                    {
                        let _ = tokio::task::spawn_blocking(move || {
                            if let Err(err) = cache.put_hash_misses_batch("sha512", &missed_hashes)
                            {
                                tracing::debug!(
                                    %err,
                                    count = missed_hashes.len(),
                                    "failed to persist modrinth hash miss negative cache"
                                );
                            }
                        })
                        .await;
                    }
                }
            }
        }

        if let Some(cache) = remote_cache {
            let pinned_ids: Vec<String> = snap.project_ids.iter().cloned().collect();
            let _ = tokio::task::spawn_blocking(move || {
                let _ = cache.sync_pinned_projects(&pinned_ids);
            })
            .await;
        }

        Ok::<_, silex_content::ContentError>(snap)
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            modrinth.update(cx, |s, cx| {
                if s.installed_refresh_seq != seq {
                    return;
                }
                s.installed_loading = false;
                if let Ok(Ok(snap)) = outcome {
                    s.installed_snapshot = Arc::new(snap);
                }
                cx.notify();
            });
        });
    })
    .detach();
}
