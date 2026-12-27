//! 已安装社区资源快照匹配逻辑单元测试。

use silex_content::modrinth::{FileHashes, ProjectVersion, VersionFile, VersionType};

use super::InstalledResourcesSnapshot;

fn make_version(id: &str, sha1: &str, sha512: &str) -> ProjectVersion {
    ProjectVersion {
        id: id.to_owned(),
        project_id: "proj-a".to_owned(),
        name: "v1".to_owned(),
        version_number: "1.0.0".to_owned(),
        changelog: None,
        version_type: VersionType::Release,
        loaders: vec!["fabric".to_owned()],
        game_versions: vec!["1.21.1".to_owned()],
        featured: false,
        downloads: 0,
        date_published: Some(String::new()),
        files: vec![VersionFile {
            url: "https://example.invalid/a.jar".to_owned(),
            filename: "a.jar".to_owned(),
            primary: true,
            size: 100,
            file_type: None,
            hashes: FileHashes {
                sha1: sha1.to_owned(),
                sha512: sha512.to_owned(),
            },
        }],
        dependencies: Vec::new(),
    }
}

#[test]
fn matches_by_project_id_version_id_and_file_hashes() {
    let mut snap = InstalledResourcesSnapshot::default();
    snap.project_ids.insert("proj-a".to_owned());
    snap.version_ids.insert("ver-1".to_owned());
    snap.sha1s.insert("deadbeef".to_owned());
    snap.sha512s.insert("cafebabe".to_owned());

    assert!(snap.is_project_installed("proj-a"));
    assert!(!snap.is_project_installed("proj-b"));
    assert!(snap.is_version_installed(&make_version("ver-1", "", "")));
    assert!(snap.is_version_installed(&make_version("ver-2", "DEADBEEF", "")));
    assert!(snap.is_version_installed(&make_version("ver-3", "", "CAFEBABE")));
    assert!(!snap.is_version_installed(&make_version("ver-4", "0000", "1111")));
}
