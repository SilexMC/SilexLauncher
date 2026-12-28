//! Modrinth 项目详情页依赖收集、乐观首屏与分组缓存单元测试。

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use silex_content::cache::{DEFAULT_MAX_CACHE_BYTES, RemoteCache};
use silex_content::modrinth::{
    CacheValidators, DependencyType, ProjectDetail, ProjectType, ProjectVersion, SearchHit,
    VersionDependency,
};
use silex_core::net::{MirrorProvider, ResourceKind};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::state::downloads::community::CommunityStoreState;
use crate::state::downloads::community::actions::cache::{
    CachedJson, cache_put_project_bundle, project_cache_key, versions_cache_key,
};
use crate::state::downloads::community::version_grouping::build_cached_detail_groups;

use super::apply::find_optimistic_detail;
use super::deps::collect_expanded_dependency_ids;
use super::fetch::{CachedSlot, ProjectBundleRequest, fetch_project_bundle};

fn make_dep(project_id: Option<&str>, dependency_type: DependencyType) -> VersionDependency {
    VersionDependency {
        version_id: None,
        project_id: project_id.map(str::to_owned),
        file_name: None,
        dependency_type,
    }
}

fn make_version(
    id: &str,
    mc: &str,
    loader: &str,
    dependencies: Vec<VersionDependency>,
) -> ProjectVersion {
    ProjectVersion {
        id: id.to_owned(),
        game_versions: vec![mc.to_owned()],
        loaders: vec![loader.to_owned()],
        dependencies,
        ..ProjectVersion::default()
    }
}

#[test]
fn collect_expanded_dependency_ids_only_scans_expanded_groups() {
    let versions = vec![
        make_version(
            "v1",
            "1.21.4",
            "fabric",
            vec![
                make_dep(Some("dep-req-214"), DependencyType::Required),
                make_dep(Some("dep-opt-214"), DependencyType::Optional),
                make_dep(Some("dep-incompat-214"), DependencyType::Incompatible),
                make_dep(Some("   "), DependencyType::Required),
                make_dep(None, DependencyType::Required),
            ],
        ),
        make_version(
            "v2",
            "1.21.4",
            "fabric",
            vec![
                make_dep(Some("dep-req-214"), DependencyType::Required),
                make_dep(Some("dep-shared"), DependencyType::Optional),
            ],
        ),
        make_version(
            "v3",
            "1.18.2",
            "fabric",
            vec![
                make_dep(Some("dep-legacy-1182"), DependencyType::Required),
                make_dep(Some("dep-shared"), DependencyType::Required),
                make_dep(Some("dep-legacy-opt"), DependencyType::Optional),
            ],
        ),
    ];

    let cached = build_cached_detail_groups(&versions, ProjectType::Mod, None, None);

    // 1. expanded_groups 为空时返回空列表
    let empty = HashSet::new();
    assert!(collect_expanded_dependency_ids(&cached.groups, &empty).is_empty());

    // 2. 仅展开 1.21.4::fabric 分组时，不包含折叠分组 1.18.2 的历史依赖
    let mut expanded = HashSet::from(["1.21.4::fabric".to_owned()]);
    let only_214 = collect_expanded_dependency_ids(&cached.groups, &expanded);
    assert_eq!(
        only_214,
        vec![
            "dep-req-214".to_owned(),
            "dep-opt-214".to_owned(),
            "dep-shared".to_owned(),
        ]
    );
    assert!(!only_214.contains(&"dep-legacy-1182".to_owned()));
    assert!(!only_214.contains(&"dep-legacy-opt".to_owned()));
    assert!(!only_214.contains(&"dep-incompat-214".to_owned()));

    // 3. 额外展开 1.18.2::fabric 分组后，能增量收集到对应依赖且保持跨分组去重
    expanded.insert("1.18.2::fabric".to_owned());
    let both = collect_expanded_dependency_ids(&cached.groups, &expanded);
    assert_eq!(
        both,
        vec![
            "dep-req-214".to_owned(),
            "dep-opt-214".to_owned(),
            "dep-shared".to_owned(),
            "dep-legacy-1182".to_owned(),
            "dep-legacy-opt".to_owned(),
        ]
    );
}

#[test]
fn build_cached_detail_groups_preserves_series_order_and_prioritizes_target() {
    let versions = vec![
        make_version("v1", "1.21.4", "fabric", vec![]),
        make_version("v2", "1.20.1", "forge", vec![]),
        make_version("v3", "24w45a", "fabric", vec![]),
    ];

    let cached = build_cached_detail_groups(
        &versions,
        ProjectType::Mod,
        Some("1.20.1".to_owned()),
        Some("forge".to_owned()),
    );

    assert!(cached.matches(ProjectType::Mod, Some("1.20.1"), Some("forge")));
    assert!(!cached.matches(ProjectType::Mod, Some("1.21.4"), Some("fabric")));
    assert_eq!(
        cached.major_series,
        vec!["1.21".to_owned(), "1.20".to_owned()]
    );
    assert!(cached.has_snapshots);
    assert_eq!(cached.groups.len(), 3);
    assert_eq!(cached.groups[0].key, "1.20.1::forge");
    assert!(cached.groups[0].recommended);
    assert_eq!(cached.groups[0].version_indices, vec![1]);
}

#[test]
fn find_optimistic_detail_prefers_search_hit_and_falls_back_to_dependency_projects() {
    let mut store = CommunityStoreState::with_limit(20);
    store.hits.push(SearchHit {
        project_id: "AANobbMI".to_owned(),
        slug: "sodium".to_owned(),
        project_type: Some(ProjectType::Mod),
        title: "Sodium".to_owned(),
        description: "Modern rendering engine".to_owned(),
        display_categories: vec!["optimization".to_owned()],
        categories: vec!["fabric".to_owned(), "optimization".to_owned()],
        versions: vec!["1.21.1".to_owned()],
        downloads: 50_000_000,
        follows: 250_000,
        icon_url: Some("https://cdn.modrinth.com/sodium.png".to_owned()),
        client_side: Some("required".to_owned()),
        server_side: Some("unsupported".to_owned()),
        ..SearchHit::default()
    });
    store.dependency_projects.insert(
        "P7dR8mSH".to_owned(),
        Arc::new(ProjectDetail {
            id: "P7dR8mSH".to_owned(),
            slug: "fabric-api".to_owned(),
            project_type: Some(ProjectType::Mod),
            title: "Fabric API".to_owned(),
            description: "Core hooks".to_owned(),
            downloads: 90_000_000,
            ..ProjectDetail::default()
        }),
    );

    let by_id = find_optimistic_detail(&store, "AANobbMI");
    assert!(by_id.is_some());
    if let Some(detail) = by_id {
        assert_eq!(detail.id, "AANobbMI");
        assert_eq!(detail.slug, "sodium");
        assert_eq!(detail.title, "Sodium");
        assert_eq!(detail.categories, vec!["optimization".to_owned()]);
        assert_eq!(detail.downloads, 50_000_000);
        assert_eq!(detail.followers, 250_000);
        assert_eq!(
            detail.icon_url.as_deref(),
            Some("https://cdn.modrinth.com/sodium.png")
        );
    }

    let by_slug = find_optimistic_detail(&store, "sodium");
    assert_eq!(by_slug.map(|d| d.id.clone()), Some("AANobbMI".to_owned()));

    let from_dep = find_optimistic_detail(&store, "P7dR8mSH");
    assert_eq!(
        from_dep.map(|d| d.title.clone()),
        Some("Fabric API".to_owned())
    );

    let from_dep_slug = find_optimistic_detail(&store, "fabric-api");
    assert_eq!(
        from_dep_slug.map(|d| d.id.clone()),
        Some("P7dR8mSH".to_owned())
    );

    assert!(find_optimistic_detail(&store, "non-existent").is_none());
}

struct DetailTempDir(PathBuf);

impl DetailTempDir {
    fn new(prefix: &str) -> std::io::Result<Self> {
        let dir = std::env::temp_dir().join(format!("silex_detail_{prefix}_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for DetailTempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct OfflineMockMirror {
    base_url: String,
}

impl MirrorProvider for OfflineMockMirror {
    fn resolve_candidates(
        &self,
        _kind: ResourceKind,
        official_url: &str,
    ) -> silex_core::Result<Vec<String>> {
        Ok(vec![
            official_url.replace("https://api.modrinth.com", &self.base_url),
        ])
    }
}

async fn spawn_failing_mock_server() -> std::io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        for _ in 0..8 {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf).await;
                let resp =
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    Ok(format!("http://{addr}"))
}

#[tokio::test]
async fn offline_fetch_project_bundle_falls_back_to_stale_cache_without_error()
-> Result<(), Box<dyn std::error::Error>> {
    let tmp = DetailTempDir::new("offline_stale")?;
    let cache = Arc::new(RemoteCache::open_in_memory(
        tmp.0.join("images"),
        DEFAULT_MAX_CACHE_BYTES,
    )?);
    let remote_cache = Some(cache);

    let cached_detail = ProjectDetail {
        id: "sodium".to_owned(),
        slug: "sodium".to_owned(),
        title: "Sodium Offline".to_owned(),
        ..ProjectDetail::default()
    };
    let cached_versions = vec![make_version("ver-offline", "1.21.1", "fabric", vec![])];
    cache_put_project_bundle(
        &remote_cache,
        "sodium",
        &cached_detail,
        &CacheValidators {
            etag: Some("\"etag-stale\"".to_owned()),
            last_modified: None,
        },
        &cached_versions,
        &CacheValidators::default(),
    );

    let base_url = spawn_failing_mock_server().await?;
    let mirror: Arc<dyn MirrorProvider> = Arc::new(OfflineMockMirror { base_url });
    let proj_key = project_cache_key("sodium");
    let vers_key = versions_cache_key("sodium");

    // 1. Stale 槽位在远端失败时自动回退至本地陈旧数据（Stale-If-Error）
    let stale_res = fetch_project_bundle(ProjectBundleRequest {
        http_client: reqwest::Client::new(),
        mirror: Arc::clone(&mirror),
        remote_cache: remote_cache.clone(),
        project_id: "sodium".to_owned(),
        proj_key: proj_key.clone(),
        vers_key: vers_key.clone(),
        proj_slot: CachedSlot::Stale(CachedJson {
            value: cached_detail.clone(),
            validators: CacheValidators {
                etag: Some("\"etag-stale\"".to_owned()),
                last_modified: None,
            },
        }),
        vers_slot: CachedSlot::Stale(CachedJson {
            value: cached_versions.clone(),
            validators: CacheValidators::default(),
        }),
        persist_to_disk: true,
        cancel: CancellationToken::new(),
    })
    .await?;
    assert_eq!(stale_res.detail.title, "Sodium Offline");
    assert_eq!(stale_res.versions.len(), 1);
    assert_eq!(stale_res.versions[0].id, "ver-offline");
    assert!(!stale_res.any_changed);

    // 2. Miss 槽位在远端失败时从 SQLite 兜底读取本地已有缓存（Stale-If-Error）
    let miss_fallback_res = fetch_project_bundle(ProjectBundleRequest {
        http_client: reqwest::Client::new(),
        mirror,
        remote_cache,
        project_id: "sodium".to_owned(),
        proj_key,
        vers_key,
        proj_slot: CachedSlot::Miss,
        vers_slot: CachedSlot::Miss,
        persist_to_disk: true,
        cancel: CancellationToken::new(),
    })
    .await?;
    assert_eq!(miss_fallback_res.detail.title, "Sodium Offline");
    assert_eq!(miss_fallback_res.versions.len(), 1);
    assert_eq!(miss_fallback_res.versions[0].id, "ver-offline");
    assert!(!miss_fallback_res.any_changed);

    Ok(())
}
