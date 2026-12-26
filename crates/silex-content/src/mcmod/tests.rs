use super::*;

#[test]
fn decodes_embedded_database_and_resolves_known_modrinth_slugs() {
    let sodium = lookup_by_slug("sodium");
    assert!(sodium.is_some(), "expected sodium in offline mcmod index");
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
}
