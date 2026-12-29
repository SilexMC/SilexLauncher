//! `silex-content::mcmod` 离线索引与 URL 构造集成测试。

use silex_content::mcmod::{build_search_url, lookup_by_slug, project_wiki_url};
use silex_content::modrinth::ProjectType;
use silex_content::test_support::database_footprint_bytes;

#[test]
fn decodes_embedded_database_and_resolves_known_modrinth_slugs() {
    let sodium = lookup_by_slug("sodium");
    assert!(sodium.is_some(), "expected sodium in offline mcmod index");
    let sodium_upper = lookup_by_slug("  SODIUM  ");
    assert_eq!(sodium, sodium_upper);

    let fabric_api = lookup_by_slug("fabric-api");
    assert!(
        fabric_api.is_some(),
        "expected fabric-api in offline mcmod index"
    );
    let url = project_wiki_url(ProjectType::Mod, "sodium", "Sodium");
    assert!(
        url.starts_with("https://www.mcmod.cn/class/") && url.ends_with(".html"),
        "unexpected wiki url: {url}"
    );
}

#[test]
fn falls_back_to_mcmod_search_for_unknown_or_non_mod_projects() {
    let unknown = project_wiki_url(ProjectType::Mod, "nonexistent-slug-xyz-99999", "My Mod");
    assert_eq!(
        unknown,
        "https://www.mcmod.cn/s?key=My+Mod&site=all&filter=0"
    );
    let modpack = project_wiki_url(ProjectType::Modpack, "sodium", "Fabulously Optimized");
    assert_eq!(
        modpack,
        "https://www.mcmod.cn/s?key=Fabulously+Optimized&site=all&filter=0"
    );
    assert!(lookup_by_slug("").is_none());
    assert!(lookup_by_slug("   ").is_none());
}

#[test]
fn compact_arena_database_has_bounded_heap_footprint() {
    // 先触发一次查询以确保惰性数据库已初始化
    let _ = lookup_by_slug("sodium");
    let total_bytes = database_footprint_bytes();
    assert!(total_bytes > 0, "expected non-empty mcmod database");
    // 紧凑 Arena + 排序索引总常驻堆内存应远低于旧版 ~4.5 MB（控制在 2 MiB 以内）
    assert!(
        total_bytes < 2 * 1024 * 1024,
        "compact mcmod db footprint too large: {total_bytes} bytes"
    );
}

#[test]
fn mcmod_public_api_regression() {
    let sodium = lookup_by_slug("sodium").expect("sodium should exist");
    assert!(sodium.wiki_id > 0);
    assert_eq!(
        project_wiki_url(ProjectType::Mod, "sodium", "Sodium"),
        format!("https://www.mcmod.cn/class/{}.html", sodium.wiki_id)
    );
    assert_eq!(
        build_search_url("Sodium Extra"),
        "https://www.mcmod.cn/s?key=Sodium+Extra&site=all&filter=0"
    );
}
