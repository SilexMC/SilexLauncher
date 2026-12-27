use super::*;

#[test]
fn community_api_auto_rewrites_to_mcim_with_official_fallback() -> Result<()> {
    let provider = DefaultMirrorProvider::new(MirrorPolicy::Auto);
    let official = "https://api.modrinth.com/v2/search?query=sodium&limit=20";
    let candidates = provider.resolve_candidates(ResourceKind::CommunityApi, official)?;
    assert_eq!(
        candidates,
        vec![
            format!("{DEFAULT_MCIM_BASE}/modrinth/v2/search?query=sodium&limit=20"),
            official.to_owned(),
        ]
    );
    Ok(())
}

#[test]
fn community_cdn_auto_rewrites_to_mcim_with_official_fallback() -> Result<()> {
    let provider = DefaultMirrorProvider::new(MirrorPolicy::Auto);
    let official = "https://cdn.modrinth.com/data/AANobbMI/icon.png";
    let candidates = provider.resolve_candidates(ResourceKind::CommunityCdn, official)?;
    assert_eq!(
        candidates,
        vec![
            format!("{DEFAULT_MCIM_BASE}/data/AANobbMI/icon.png"),
            official.to_owned(),
        ]
    );
    Ok(())
}

#[test]
fn community_official_only_keeps_official_url() -> Result<()> {
    let provider = DefaultMirrorProvider::new(MirrorPolicy::OfficialOnly);
    let api_url = "https://api.modrinth.com/v2/project/sodium";
    let cdn_url = "https://cdn.modrinth.com/data/AANobbMI/versions/1/sodium.jar";

    assert_eq!(
        provider.resolve_candidates(ResourceKind::CommunityApi, api_url)?,
        vec![api_url.to_owned()]
    );
    assert_eq!(
        provider.resolve_candidates(ResourceKind::CommunityCdn, cdn_url)?,
        vec![cdn_url.to_owned()]
    );
    Ok(())
}

#[test]
fn community_bmclapi_only_prefers_mcim_without_official_fallback() -> Result<()> {
    let provider = DefaultMirrorProvider::new(MirrorPolicy::BmclapiOnly);
    let api_url = "https://api.modrinth.com/v2/project/sodium";
    let cdn_url = "https://cdn.modrinth.com/data/AANobbMI/icon.png";

    assert_eq!(
        provider.resolve_candidates(ResourceKind::CommunityApi, api_url)?,
        vec![format!("{DEFAULT_MCIM_BASE}/modrinth/v2/project/sodium")]
    );
    assert_eq!(
        provider.resolve_candidates(ResourceKind::CommunityCdn, cdn_url)?,
        vec![format!("{DEFAULT_MCIM_BASE}/data/AANobbMI/icon.png")]
    );
    Ok(())
}

#[test]
fn community_custom_policy_falls_back_to_official() -> Result<()> {
    let provider = DefaultMirrorProvider::new(MirrorPolicy::Custom {
        base_url: "https://mirror.example.com".to_owned(),
        fallback_official: false,
    });
    let api_url = "https://api.modrinth.com/v2/search?q=iris";
    let cdn_url = "https://cdn.modrinth.com/data/abc/icon.png";

    assert_eq!(
        provider.resolve_candidates(ResourceKind::CommunityApi, api_url)?,
        vec![api_url.to_owned()]
    );
    assert_eq!(
        provider.resolve_candidates(ResourceKind::CommunityCdn, cdn_url)?,
        vec![cdn_url.to_owned()]
    );
    Ok(())
}

#[test]
fn community_non_modrinth_hosts_are_not_rewritten() -> Result<()> {
    let auto = DefaultMirrorProvider::new(MirrorPolicy::Auto);
    let bmcl = DefaultMirrorProvider::new(MirrorPolicy::BmclapiOnly);
    let other_api = "https://api.curseforge.com/v1/mods/search";
    let other_cdn = "https://edge.forgecdn.net/files/1234/mod.jar";

    assert_eq!(
        auto.resolve_candidates(ResourceKind::CommunityApi, other_api)?,
        vec![other_api.to_owned()]
    );
    assert_eq!(
        bmcl.resolve_candidates(ResourceKind::CommunityApi, other_api)?,
        vec![other_api.to_owned()]
    );
    assert_eq!(
        auto.resolve_candidates(ResourceKind::CommunityCdn, other_cdn)?,
        vec![other_cdn.to_owned()]
    );
    assert_eq!(
        bmcl.resolve_candidates(ResourceKind::CommunityCdn, other_cdn)?,
        vec![other_cdn.to_owned()]
    );
    Ok(())
}

#[test]
fn from_app_config_routes_file_version_list_and_community_independently() -> Result<()> {
    let mut cfg = crate::platform::config::AppConfig::with_default_minecraft_dir(
        std::path::PathBuf::from("mc"),
    );
    cfg.mirror = MirrorPolicy::BmclapiOnly;
    cfg.version_list_mirror = crate::platform::config::SourceMirrorMode::OfficialOnly;
    cfg.community_mirror = crate::platform::config::SourceMirrorMode::Auto;

    let provider = DefaultMirrorProvider::from_app_config(&cfg);
    let version_url = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
    let asset_url = "https://resources.download.minecraft.net/ab/abcdef";
    let modrinth_api = "https://api.modrinth.com/v2/search?query=sodium";

    assert_eq!(
        provider.resolve_candidates(ResourceKind::VersionMetadata, version_url)?,
        vec![version_url.to_owned()]
    );
    assert_eq!(
        provider.resolve_candidates(ResourceKind::AssetObject, asset_url)?,
        vec!["https://bmclapi2.bangbang93.com/assets/ab/abcdef".to_owned()]
    );
    assert_eq!(
        provider.resolve_candidates(ResourceKind::CommunityApi, modrinth_api)?,
        vec![
            "https://mod.mcimirror.top/modrinth/v2/search?query=sodium".to_owned(),
            modrinth_api.to_owned(),
        ]
    );
    Ok(())
}

#[test]
fn community_file_name_format_sanitizes_and_deduplicates_prefix() {
    use crate::platform::config::CommunityFileNameFormat;

    assert_eq!(
        CommunityFileNameFormat::Original
            .format_file_name("create-1.21.1-6.0.4.jar", Some("Create")),
        "create-1.21.1-6.0.4.jar"
    );
    assert_eq!(
        CommunityFileNameFormat::BracketTitle
            .format_file_name("create-1.21.1-6.0.4.jar", Some("Create: Steam/Rails")),
        "[Create Steam Rails] create-1.21.1-6.0.4.jar"
    );
    assert_eq!(
        CommunityFileNameFormat::DashTitle
            .format_file_name("create-1.21.1-6.0.4.jar", Some("Create")),
        "Create - create-1.21.1-6.0.4.jar"
    );
    assert_eq!(
        CommunityFileNameFormat::BracketTitle
            .format_file_name("[Create] create-1.21.1-6.0.4.jar", Some("Create")),
        "[Create] create-1.21.1-6.0.4.jar"
    );
}
