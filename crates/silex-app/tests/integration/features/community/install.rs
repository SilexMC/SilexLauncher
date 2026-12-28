//! Modrinth 社区资源兼容版本选取单元测试。

use silex_app::test_support::features::community::pick_best_compatible_version;
use silex_content::modrinth::{ProjectType, ProjectVersion, VersionType};

fn make_ver(
    id: &str,
    vt: VersionType,
    mc: &[&str],
    loaders: &[&str],
    date: &str,
) -> ProjectVersion {
    ProjectVersion {
        id: id.to_owned(),
        project_id: "p1".to_owned(),
        name: id.to_owned(),
        version_number: "1.0".to_owned(),
        changelog: None,
        version_type: vt,
        loaders: loaders.iter().map(|s| (*s).to_owned()).collect(),
        game_versions: mc.iter().map(|s| (*s).to_owned()).collect(),
        featured: false,
        downloads: 0,
        date_published: Some(date.to_owned()),
        files: Vec::new(),
        dependencies: Vec::new(),
    }
}

#[test]
fn picks_newest_release_matching_mc_and_loader() {
    let versions = vec![
        make_ver(
            "alpha-new",
            VersionType::Alpha,
            &["1.21.1"],
            &["fabric"],
            "2026-05-01T00:00:00Z",
        ),
        make_ver(
            "rel-old",
            VersionType::Release,
            &["1.21.1"],
            &["fabric"],
            "2026-03-01T00:00:00Z",
        ),
        make_ver(
            "rel-new",
            VersionType::Release,
            &["1.21.1"],
            &["fabric"],
            "2026-04-01T00:00:00Z",
        ),
        make_ver(
            "rel-forge",
            VersionType::Release,
            &["1.21.1"],
            &["forge"],
            "2026-06-01T00:00:00Z",
        ),
    ];

    let picked =
        pick_best_compatible_version(&versions, ProjectType::Mod, "1.21.1", Some("fabric"));
    assert_eq!(picked.map(|v| v.id.as_str()), Some("rel-new"));
}

#[test]
fn ignores_loader_for_resource_packs_and_shaders() {
    let versions = vec![make_ver(
        "rp-1",
        VersionType::Release,
        &["1.21.1"],
        &["minecraft"],
        "2026-04-01T00:00:00Z",
    )];

    let picked = pick_best_compatible_version(
        &versions,
        ProjectType::ResourcePack,
        "1.21.1",
        Some("fabric"),
    );
    assert_eq!(picked.map(|v| v.id.as_str()), Some("rp-1"));
}
