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
