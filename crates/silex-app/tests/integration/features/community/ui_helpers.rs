//! Modrinth 社区资源 UI 辅助纯函数单元测试。

use silex_app::test_support::features::community::{
    available_mc_versions, build_install_target, category_options_for, collapse_single_line,
    compute_pagination, format_compact_count, format_file_size, group_versions_by_mc,
    loader_options_for, required_dependency_count,
};
use silex_content::modrinth::{
    DependencyType, InstallTarget, ProjectType, ProjectVersion, VersionDependency,
};
use silex_content::store::ResourceKind;
use silex_core::minecraft::{LatestVersions, VersionEntry, VersionManifest, VersionType};

fn sample_version(id: &str, mc_versions: &[&str], deps: Vec<DependencyType>) -> ProjectVersion {
    ProjectVersion {
        id: id.to_owned(),
        project_id: "proj-1".to_owned(),
        name: id.to_owned(),
        version_number: id.to_owned(),
        game_versions: mc_versions.iter().map(|s| (*s).to_owned()).collect(),
        dependencies: deps
            .into_iter()
            .enumerate()
            .map(|(idx, dependency_type)| VersionDependency {
                version_id: None,
                project_id: Some(format!("dep-{idx}")),
                file_name: None,
                dependency_type,
            })
            .collect(),
        ..ProjectVersion::default()
    }
}

#[test]
fn group_versions_by_mc_preserves_order_and_buckets_untagged() {
    let versions = vec![
        sample_version("v1", &["1.21.4", "1.21.3"], vec![]),
        sample_version("v2", &["1.20.1"], vec![]),
        sample_version("v3", &["1.21.4"], vec![]),
        sample_version("v4", &[], vec![]),
    ];

    let groups = group_versions_by_mc(&versions, ProjectType::Mod);
    assert_eq!(groups.len(), 3);
    assert_eq!(groups[0].mc_version, "1.21.4");
    assert_eq!(groups[0].version_indices.len(), 2);
    assert_eq!(versions[groups[0].version_indices[0]].id, "v1");
    assert_eq!(versions[groups[0].version_indices[1]].id, "v3");
    assert_eq!(groups[1].mc_version, "1.20.1");
    assert_eq!(groups[1].version_indices.len(), 1);
    assert_eq!(groups[2].mc_version, "");
    assert_eq!(versions[groups[2].version_indices[0]].id, "v4");
}

#[test]
fn required_dependency_count_ignores_non_required_dependencies() {
    let ver = sample_version(
        "v-deps",
        &["1.21.4"],
        vec![
            DependencyType::Required,
            DependencyType::Optional,
            DependencyType::Incompatible,
            DependencyType::Embedded,
            DependencyType::Required,
        ],
    );
    assert_eq!(required_dependency_count(&ver), 2);
}

#[test]
fn compute_pagination_handles_empty_first_middle_and_last_pages() {
    let empty = compute_pagination(0, 20, 0, 0);
    assert_eq!(empty.start, 0);
    assert_eq!(empty.end, 0);
    assert_eq!(empty.page, 1);
    assert_eq!(empty.total_pages, 1);
    assert!(!empty.has_prev);
    assert!(!empty.has_next);

    let first = compute_pagination(0, 20, 45, 20);
    assert_eq!(first.start, 1);
    assert_eq!(first.end, 20);
    assert_eq!(first.page, 1);
    assert_eq!(first.total_pages, 3);
    assert!(!first.has_prev);
    assert!(first.has_next);

    let middle = compute_pagination(20, 20, 45, 20);
    assert_eq!(middle.start, 21);
    assert_eq!(middle.end, 40);
    assert_eq!(middle.page, 2);
    assert!(middle.has_prev);
    assert!(middle.has_next);

    let last = compute_pagination(40, 20, 45, 5);
    assert_eq!(last.start, 41);
    assert_eq!(last.end, 45);
    assert_eq!(last.page, 3);
    assert!(last.has_prev);
    assert!(!last.has_next);
}

#[test]
fn compact_count_and_file_size_format_thresholds() {
    assert_eq!(format_compact_count(42), "42");
    assert_eq!(format_compact_count(1_500), "1.5K");
    assert_eq!(format_compact_count(2_340_000), "2.3M");

    assert_eq!(format_file_size(512), "512 B");
    assert_eq!(format_file_size(2048), "2 KB");
    assert_eq!(format_file_size(5 * 1024 * 1024), "5.0 MB");
    assert_eq!(format_file_size(2 * 1024 * 1024 * 1024), "2.00 GB");
}

#[test]
fn collapse_single_line_normalizes_newlines_and_whitespace() {
    assert_eq!(
        collapse_single_line(
            "A shader aimed at maximum speed while maintaining good visuals.\r\n\nScalable from low to high end computers."
        ),
        "A shader aimed at maximum speed while maintaining good visuals. Scalable from low to high end computers."
    );
    assert_eq!(collapse_single_line("  foo\t\tbar\nbaz  "), "foo bar baz");
    assert_eq!(collapse_single_line(" \r\n\t "), "");
}

#[test]
fn build_install_target_handles_all_five_project_types() {
    assert_eq!(build_install_target(ProjectType::Mod, "  ", None), None);
    assert_eq!(
        build_install_target(ProjectType::Mod, "inst-1", None),
        Some(InstallTarget::InstanceDir {
            instance_id: "inst-1".to_owned(),
            kind: ResourceKind::Mod,
        })
    );
    assert_eq!(
        build_install_target(ProjectType::ResourcePack, "inst-1", None),
        Some(InstallTarget::InstanceDir {
            instance_id: "inst-1".to_owned(),
            kind: ResourceKind::ResourcePack,
        })
    );
    assert_eq!(
        build_install_target(ProjectType::Shader, "inst-1", None),
        Some(InstallTarget::InstanceDir {
            instance_id: "inst-1".to_owned(),
            kind: ResourceKind::ShaderPack,
        })
    );
    assert_eq!(
        build_install_target(ProjectType::DataPack, "inst-1", None),
        None
    );
    assert_eq!(
        build_install_target(ProjectType::DataPack, "inst-1", Some("MyWorld")),
        Some(InstallTarget::WorldDataPack {
            instance_id: "inst-1".to_owned(),
            world_folder: "MyWorld".to_owned(),
        })
    );
    assert_eq!(
        build_install_target(ProjectType::Modpack, "inst-1", None),
        None
    );
}

#[test]
fn available_mc_versions_deduplicates_manifest_releases() {
    let manifest = VersionManifest {
        latest: LatestVersions {
            release: "1.21.5".to_owned(),
            snapshot: "25w02a".to_owned(),
        },
        versions: vec![
            VersionEntry {
                id: "25w02a".to_owned(),
                version_type: VersionType::Snapshot,
                url: String::new(),
                time: String::new(),
                release_time: String::new(),
                sha1: None,
                compliance_level: None,
            },
            VersionEntry {
                id: "1.21.5".to_owned(),
                version_type: VersionType::Release,
                url: String::new(),
                time: String::new(),
                release_time: String::new(),
                sha1: None,
                compliance_level: None,
            },
            VersionEntry {
                id: "1.21.4".to_owned(),
                version_type: VersionType::Release,
                url: String::new(),
                time: String::new(),
                release_time: String::new(),
                sha1: None,
                compliance_level: None,
            },
        ],
    };
    let list = available_mc_versions(Some(&manifest));
    assert_eq!(list[0], "1.21.5");
    assert_eq!(list[1], "1.21.4");
    assert_eq!(list.iter().filter(|v| *v == "1.21.4").count(), 1);
    let unique: std::collections::HashSet<&String> = list.iter().collect();
    assert_eq!(unique.len(), list.len());
}

#[test]
fn filter_option_i18n_keys_exist_in_zh_cn_locale() {
    let zh_yaml = include_str!("../../../../locales/zh-CN.yml");
    let (zh_keys, _) = crate::infra::i18n::parse_locale_leaf_keys(zh_yaml);
    let types = [
        ProjectType::Mod,
        ProjectType::Modpack,
        ProjectType::DataPack,
        ProjectType::ResourcePack,
        ProjectType::Shader,
    ];
    for pt in types {
        for opt in loader_options_for(pt) {
            assert!(
                zh_keys.contains(opt.i18n_key),
                "missing loader i18n key: {}",
                opt.i18n_key
            );
        }
        for opt in category_options_for(pt) {
            assert!(
                zh_keys.contains(opt.i18n_key),
                "missing category i18n key: {}",
                opt.i18n_key
            );
        }
    }
}
