//! Modrinth 项目详情页依赖收集、乐观首屏与分组缓存单元测试。

use std::collections::HashSet;
use std::sync::Arc;

use silex_content::modrinth::{
    DependencyType, ProjectDetail, ProjectType, ProjectVersion, SearchHit, VersionDependency,
};

use crate::state::downloads::community::CommunityStoreState;
use crate::state::downloads::community::version_grouping::build_cached_detail_groups;

use super::apply::find_optimistic_detail;
use super::deps::collect_expanded_dependency_ids;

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
