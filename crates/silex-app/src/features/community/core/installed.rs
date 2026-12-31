//! 目标实例已安装社区资源快照查询（用于列表页与详情页「已安装」状态检测）。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::{App, AsyncApp};
use silex_content::modrinth::{HashAlgorithmKind, ModrinthClient, ProjectVersion};
use silex_content::store::ResourceManager;
use tokio_util::sync::CancellationToken;

use crate::app::AppState;
use crate::infra::runtime::TokioRuntime;

/// 目标实例当前已安装社区资源的轻量索引快照。
#[derive(Debug, Clone, Default)]
pub struct InstalledResourcesSnapshot {
    /// 快照对应的实例 ID。
    pub(crate) instance_id: Option<String>,
    /// 已安装的 Modrinth 项目 ID 集合。
    pub project_ids: HashSet<String>,
    /// 已安装的 Modrinth 版本 ID 集合。
    pub version_ids: HashSet<String>,
    /// 已安装文件的 SHA-256 哈希集合（小写）。
    pub(crate) sha256s: HashSet<String>,
    /// 已安装文件的 SHA-1 哈希集合（小写）。
    pub sha1s: HashSet<String>,
    /// 已安装文件的 SHA-512 哈希集合（小写）。
    pub sha512s: HashSet<String>,
}

impl InstalledResourcesSnapshot {
    /// 判断指定 Modrinth 项目 ID 是否已安装于当前目标实例。
    pub fn is_project_installed(&self, project_id: &str) -> bool {
        !project_id.is_empty() && self.project_ids.contains(project_id)
    }

    /// 判断指定 Modrinth 版本是否已安装于当前目标实例（优先比对版本 ID，回退比对主文件哈希）。
    pub fn is_version_installed(&self, version: &ProjectVersion) -> bool {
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
    let (layout, http_client, mirror, remote_cache, modrinth) = {
        let app = cx.global::<AppState>();
        (
            app.config.storage_layout(),
            app.http_client(),
            app.mirror_provider(),
            app.remote_cache(),
            crate::features::community::CommunityStoreGlobal::entity(cx),
        )
    };
    let seq = modrinth.update(cx, |s, cx| {
        s.install.installed_refresh_seq = s.install.installed_refresh_seq.wrapping_add(1);
        s.install.installed_loading = true;
        if s.install.installed_snapshot.instance_id.as_deref() != Some(instance_id.as_str()) {
            s.install.installed_snapshot = Arc::new(InstalledResourcesSnapshot {
                instance_id: Some(instance_id.clone()),
                ..InstalledResourcesSnapshot::default()
            });
        }
        cx.notify();
        s.install.installed_refresh_seq
    });

    let Some(task) = TokioRuntime::spawn(cx, async move {
        let mgr = ResourceManager::open(layout)?;
        let views = mgr.list_instance_resources(&instance_id, None)?;

        let mut snap = InstalledResourcesSnapshot {
            instance_id: Some(instance_id),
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
                let has_pid = if let Some(pid) = blob.modrinth_project_id.filter(|s| !s.is_empty())
                {
                    snap.project_ids.insert(pid);
                    true
                } else {
                    false
                };
                if let Some(vid) = blob.modrinth_version_id.filter(|s| !s.is_empty()) {
                    snap.version_ids.insert(vid);
                }
                let sha512 = blob.hashes.sha512.trim().to_ascii_lowercase();
                if !sha512.is_empty() {
                    if !has_pid {
                        snap.sha512s.insert(sha512.clone());
                        sha512_to_sha256.insert(sha512.clone(), blob.hashes.sha256);
                        unknown_sha512s.push(sha512);
                    } else {
                        snap.sha512s.insert(sha512);
                    }
                }
            }
        }

        if !unknown_sha512s.is_empty() {
            let query_sha512s = if let Some(cache) = remote_cache.as_ref().map(Arc::clone) {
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
                        if let Some(sha256) = sha512_to_sha256.get(&lower)
                            && let Err(err) = mgr.index().update_modrinth_cache(
                                sha256,
                                Some(&ver.project_id),
                                Some(&ver.id),
                            )
                        {
                            tracing::warn!(
                                %sha256,
                                project_id = %ver.project_id,
                                error = %err,
                                "更新已安装资源的 Modrinth 索引缓存失败"
                            );
                        }
                        matched_hashes.insert(lower);
                        if !ver.project_id.is_empty() {
                            snap.project_ids.insert(ver.project_id);
                        }
                        if !ver.id.is_empty() {
                            snap.version_ids.insert(ver.id);
                        }
                    }

                    let missed_hashes: Vec<String> = query_sha512s
                        .into_iter()
                        .filter(|h| !matched_hashes.contains(&h.to_ascii_lowercase()))
                        .collect();
                    if !missed_hashes.is_empty()
                        && let Some(cache) = remote_cache.as_ref().map(Arc::clone)
                    {
                        drop(
                            tokio::task::spawn_blocking(move || {
                                if let Err(err) =
                                    cache.put_hash_misses_batch("sha512", &missed_hashes)
                                {
                                    tracing::debug!(
                                        %err,
                                        count = missed_hashes.len(),
                                        "failed to persist modrinth hash miss negative cache"
                                    );
                                }
                            })
                            .await,
                        );
                    }
                }
            }
        }

        if let Some(cache) = remote_cache {
            let pinned_ids: Vec<String> = snap.project_ids.iter().cloned().collect();
            drop(
                tokio::task::spawn_blocking(move || {
                    if let Err(err) = cache.sync_pinned_projects(&pinned_ids) {
                        tracing::warn!(error = %err, "同步已固定 Modrinth 项目缓存失败");
                    }
                })
                .await,
            );
        }

        Ok::<_, silex_content::ContentError>(snap)
    }) else {
        return;
    };

    cx.spawn(async move |cx: &mut AsyncApp| {
        let outcome = task.await;
        cx.update(|cx| {
            modrinth.update(cx, |s, cx| {
                if s.install.installed_refresh_seq != seq {
                    return;
                }
                s.install.installed_loading = false;
                if let Ok(Ok(snap)) = outcome {
                    s.install.installed_snapshot = Arc::new(snap);
                }
                cx.notify();
            });
        });
    })
    .detach();
}
