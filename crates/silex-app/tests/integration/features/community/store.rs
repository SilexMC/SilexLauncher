//! Modrinth 社区资源分类映射与搜索查询构造测试。

use silex_app::test_support::features::community::{CommunityStoreState, category_to_project_type};
use silex_app::test_support::features::downloads::DownloadCategory;
use silex_content::modrinth::ProjectType;

#[test]
fn category_to_project_type_maps_five_community_categories() {
    assert_eq!(
        category_to_project_type(DownloadCategory::Mods),
        Some(ProjectType::Mod)
    );
    assert_eq!(
        category_to_project_type(DownloadCategory::Modpacks),
        Some(ProjectType::Modpack)
    );
    assert_eq!(
        category_to_project_type(DownloadCategory::Datapacks),
        Some(ProjectType::DataPack)
    );
    assert_eq!(
        category_to_project_type(DownloadCategory::Resourcepacks),
        Some(ProjectType::ResourcePack)
    );
    assert_eq!(
        category_to_project_type(DownloadCategory::Shaders),
        Some(ProjectType::Shader)
    );
    assert_eq!(category_to_project_type(DownloadCategory::Minecraft), None);
    assert_eq!(category_to_project_type(DownloadCategory::Tasks), None);
}

#[test]
fn modrinth_store_builds_normalized_search_query() {
    let mut state = CommunityStoreState::new();
    state.search.project_type = ProjectType::Mod;
    state.search.query = "  sodium  ".to_owned();
    state.search.game_version = Some("1.21.4".to_owned());
    state.search.loader = Some("fabric".to_owned());
    state.search.categories = vec!["optimization".to_owned()];
    state.search.offset = 20;
    state.search.limit = 15;

    let query = state.build_search_query();
    assert_eq!(query.query.as_deref(), Some("sodium"));
    assert_eq!(query.project_type, Some(ProjectType::Mod));
    assert_eq!(query.game_versions, vec!["1.21.4".to_owned()]);
    assert_eq!(query.loaders, vec!["fabric".to_owned()]);
    assert_eq!(query.categories, vec!["optimization".to_owned()]);
    assert_eq!(query.offset, 20);
    assert_eq!(query.limit, 15);
}
