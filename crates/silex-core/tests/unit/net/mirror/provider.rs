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
    let mut cfg =
        crate::config::AppConfig::with_default_minecraft_dir(std::path::PathBuf::from("mc"));
    cfg.mirror = MirrorPolicy::BmclapiOnly;
    cfg.version_list_mirror = SourceMirrorMode::OfficialOnly;
    cfg.community_mirror = SourceMirrorMode::Auto;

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
    use crate::config::CommunityFileNameFormat;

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

#[test]
fn rate_limit_429_immediately_demotes_host_and_recovers_after_cooldown() -> Result<()> {
    let provider = DefaultMirrorProvider::new(MirrorPolicy::Auto);
    let official = "https://api.modrinth.com/v2/search?query=sodium";
    let mirror = format!("{DEFAULT_MCIM_BASE}/modrinth/v2/search?query=sodium");
    let t0 = Instant::now();

    assert_eq!(
        provider.resolve_candidates_at(ResourceKind::CommunityApi, official, t0)?,
        vec![mirror.clone(), official.to_owned()]
    );

    // 429 立即触发 45s 熔断降级
    provider.report_failure_at(&mirror, true, t0);
    assert_eq!(
        provider.resolve_candidates_at(
            ResourceKind::CommunityApi,
            official,
            t0 + Duration::from_secs(10),
        )?,
        vec![official.to_owned(), mirror.clone()]
    );
    assert_eq!(
        provider.resolve_candidates_at(
            ResourceKind::CommunityApi,
            official,
            t0 + Duration::from_secs(44),
        )?,
        vec![official.to_owned(), mirror.clone()]
    );

    // 冷却期满（45s）自动恢复原优先级
    assert_eq!(
        provider.resolve_candidates_at(
            ResourceKind::CommunityApi,
            official,
            t0 + Duration::from_secs(45),
        )?,
        vec![mirror, official.to_owned()]
    );
    Ok(())
}

#[test]
fn consecutive_failures_apply_exponential_cooldown_and_success_resets() -> Result<()> {
    let provider = DefaultMirrorProvider::new(MirrorPolicy::Auto);
    let official = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
    let mirror = format!("{DEFAULT_BMCLAPI_BASE}/mc/game/version_manifest_v2.json");
    let t0 = Instant::now();

    // 第 1、2 次普通瞬态失败未达熔断门槛，不触发冷却
    provider.report_failure_at(&mirror, false, t0);
    assert_eq!(
        provider.resolve_candidates_at(
            ResourceKind::VersionMetadata,
            official,
            t0 + Duration::from_secs(1),
        )?,
        vec![mirror.clone(), official.to_owned()]
    );
    provider.report_failure_at(&mirror, false, t0 + Duration::from_secs(1));
    assert_eq!(
        provider.resolve_candidates_at(
            ResourceKind::VersionMetadata,
            official,
            t0 + Duration::from_secs(2),
        )?,
        vec![mirror.clone(), official.to_owned()]
    );

    // 第 3 次连续失败达到熔断门槛：15s 冷却
    let t1 = t0 + Duration::from_secs(2);
    provider.report_failure_at(&mirror, false, t1);
    assert_eq!(
        provider.resolve_candidates_at(
            ResourceKind::VersionMetadata,
            official,
            t1 + Duration::from_secs(14),
        )?,
        vec![official.to_owned(), mirror.clone()]
    );
    assert_eq!(
        provider.resolve_candidates_at(
            ResourceKind::VersionMetadata,
            official,
            t1 + Duration::from_secs(15),
        )?,
        vec![mirror.clone(), official.to_owned()]
    );

    // 第 4 次连续失败：30s 冷却
    let t2 = t1 + Duration::from_secs(15);
    provider.report_failure_at(&mirror, false, t2);
    assert_eq!(
        provider.resolve_candidates_at(
            ResourceKind::VersionMetadata,
            official,
            t2 + Duration::from_secs(29),
        )?,
        vec![official.to_owned(), mirror.clone()]
    );

    // 第 5 次连续失败：60s 冷却
    let t3 = t2 + Duration::from_secs(30);
    provider.report_failure_at(&mirror, false, t3);
    assert_eq!(
        provider.resolve_candidates_at(
            ResourceKind::VersionMetadata,
            official,
            t3 + Duration::from_secs(59),
        )?,
        vec![official.to_owned(), mirror.clone()]
    );

    // 上报成功后立刻清零连续失败并解除冷却
    provider.report_success(&mirror, Duration::from_millis(80));
    assert_eq!(
        provider.resolve_candidates_at(
            ResourceKind::VersionMetadata,
            official,
            t3 + Duration::from_secs(1),
        )?,
        vec![mirror.clone(), official.to_owned()]
    );

    // 清零后再次出现单次普通失败不会立刻重新触发冷却
    provider.report_failure_at(&mirror, false, t3 + Duration::from_secs(2));
    assert_eq!(
        provider.resolve_candidates_at(
            ResourceKind::VersionMetadata,
            official,
            t3 + Duration::from_secs(3),
        )?,
        vec![mirror, official.to_owned()]
    );
    Ok(())
}

#[test]
fn ema_latency_promotes_significantly_faster_candidate_with_hysteresis() -> Result<()> {
    let provider = DefaultMirrorProvider::new(MirrorPolicy::Auto);
    let official = "https://api.modrinth.com/v2/project/sodium";
    let mirror = format!("{DEFAULT_MCIM_BASE}/modrinth/v2/project/sodium");
    let now = Instant::now();

    // 差距很小时（120ms vs 100ms）受滞后防抖保护，保持默认优先级
    provider.report_success(&mirror, Duration::from_millis(120));
    provider.report_success(official, Duration::from_millis(100));
    assert_eq!(
        provider.resolve_candidates_at(ResourceKind::CommunityApi, official, now)?,
        vec![mirror.clone(), official.to_owned()]
    );

    // 当官方源显著更快（镜像 EMA 升高，官方 60ms）时，自动将官方源排到前面
    for _ in 0..5 {
        provider.report_success(&mirror, Duration::from_millis(400));
        provider.report_success(official, Duration::from_millis(60));
    }
    assert_eq!(
        provider.resolve_candidates_at(ResourceKind::CommunityApi, official, now)?,
        vec![official.to_owned(), mirror]
    );

    // 单源模式不受 EMA 排序影响
    let official_only = DefaultMirrorProvider::new(MirrorPolicy::OfficialOnly);
    official_only.report_success(official, Duration::from_millis(500));
    assert_eq!(
        official_only.resolve_candidates_at(ResourceKind::CommunityApi, official, now)?,
        vec![official.to_owned()]
    );
    Ok(())
}
