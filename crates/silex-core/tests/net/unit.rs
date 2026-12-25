//! `net/{client,hash,mirror}` 单元测试（与生产代码物理分离）。

use std::path::PathBuf;
use std::time::Duration;

use silex_core::config::{AppConfig, LauncherPaths, ProxyConfig};
use silex_core::error::{CoreError, Result};
use silex_core::net::{
    DefaultMirrorProvider, ExpectedHash, HashAlgorithm, HttpClientOptions, MirrorPolicy,
    MirrorProvider, ResourceKind, build_http_client, build_http_client_for_proxy,
    default_user_agent, hash_bytes, validate_proxy_url, verify_file,
};
use uuid::Uuid;

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn default_user_agent_matches_package_version() {
    let ua = default_user_agent();
    assert_eq!(ua, format!("SilexLauncher/{}", env!("CARGO_PKG_VERSION")));
    assert!(ua.starts_with("SilexLauncher/"));
}

#[test]
fn system_and_direct_proxies_build_client_successfully() -> Result<()> {
    let _system = build_http_client_for_proxy(&ProxyConfig::System)?;
    let _direct = build_http_client_for_proxy(&ProxyConfig::Direct)?;

    let paths = LauncherPaths::from_root("sandbox");
    let cfg = AppConfig::with_default_minecraft_dir(paths.default_minecraft_dir());
    let opts = HttpClientOptions::from_app_config(&cfg);
    assert_eq!(opts.proxy, ProxyConfig::System);
    assert_eq!(opts.request_timeout, None);
    let _from_cfg = build_http_client(&opts)?;
    Ok(())
}

#[test]
fn custom_proxy_supports_http_https_socks5_and_socks5h() -> Result<()> {
    let valid_urls = [
        "http://127.0.0.1:7890",
        "https://proxy.example.com:8443",
        "socks5://127.0.0.1:1080",
        "socks5h://127.0.0.1:1080",
    ];

    for raw in valid_urls {
        let parsed = validate_proxy_url(raw)?;
        assert!(parsed.host_str().is_some());
        let _client = build_http_client_for_proxy(&ProxyConfig::Custom {
            url: raw.to_owned(),
        })?;
    }
    Ok(())
}

#[test]
fn invalid_proxy_urls_return_invalid_config_error() {
    let invalid_urls = [
        "",
        "   ",
        "not a valid url",
        "ftp://127.0.0.1:21",
        "http:///path",
        "socks5:///path",
    ];

    for raw in invalid_urls {
        let err = validate_proxy_url(raw);
        assert!(
            matches!(err, Err(CoreError::InvalidConfig { .. })),
            "expected InvalidConfig for '{raw}', got: {err:?}"
        );

        let build_err = build_http_client_for_proxy(&ProxyConfig::Custom {
            url: raw.to_owned(),
        });
        assert!(
            matches!(build_err, Err(CoreError::InvalidConfig { .. })),
            "expected InvalidConfig when building client for '{raw}', got: {build_err:?}"
        );
    }
}

#[test]
fn empty_user_agent_or_zero_timeouts_are_rejected() {
    let cases = [
        HttpClientOptions {
            user_agent: "   ".to_owned(),
            ..HttpClientOptions::default()
        },
        HttpClientOptions {
            connect_timeout: Duration::ZERO,
            ..HttpClientOptions::default()
        },
        HttpClientOptions {
            read_timeout: Duration::ZERO,
            ..HttpClientOptions::default()
        },
        HttpClientOptions {
            request_timeout: Some(Duration::ZERO),
            ..HttpClientOptions::default()
        },
    ];

    for opts in &cases {
        assert!(matches!(
            build_http_client(opts),
            Err(CoreError::InvalidConfig { .. })
        ));
    }
}

#[test]
fn hash_bytes_computes_standard_sha1_and_sha256() {
    assert_eq!(
        hash_bytes(HashAlgorithm::Sha1, b"hello world"),
        "2aae6c35c94fcfb415dbe95f408b9ce91ee846ed"
    );
    assert_eq!(
        hash_bytes(HashAlgorithm::Sha256, b"hello world"),
        "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
    );
}

#[tokio::test]
async fn verify_file_checks_existence_size_and_case_insensitive_hash() -> Result<()> {
    let path = std::env::temp_dir().join(format!("silex-hash-{}.bin", Uuid::new_v4()));
    let _guard = TempFileGuard(path.clone());

    let expected = ExpectedHash::sha1("2AAE6C35C94FCFB415DBE95F408B9CE91EE846ED");
    assert!(!verify_file(&path, Some(11), Some(&expected)).await?);

    tokio::fs::write(&path, b"hello world")
        .await
        .map_err(|source| CoreError::Io {
            path: path.clone(),
            source,
        })?;

    assert!(verify_file(&path, Some(11), Some(&expected)).await?);
    assert!(!verify_file(&path, Some(10), Some(&expected)).await?);
    assert!(!verify_file(&path, None, None).await?);

    let wrong_hash = ExpectedHash::sha256("0000");
    assert!(!verify_file(&path, Some(11), Some(&wrong_hash)).await?);
    Ok(())
}

#[test]
fn auto_policy_prefers_bmclapi_with_official_fallback() -> Result<()> {
    let provider = DefaultMirrorProvider::new(MirrorPolicy::Auto);

    let manifest = provider.resolve_candidates(
        ResourceKind::VersionMetadata,
        "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json",
    )?;
    assert_eq!(
        manifest,
        vec![
            "https://bmclapi2.bangbang93.com/mc/game/version_manifest_v2.json",
            "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json",
        ]
    );

    let asset = provider.resolve_candidates(
        ResourceKind::AssetObject,
        "https://resources.download.minecraft.net/ab/abcdef1234",
    )?;
    assert_eq!(
        asset,
        vec![
            "https://bmclapi2.bangbang93.com/assets/ab/abcdef1234",
            "https://resources.download.minecraft.net/ab/abcdef1234",
        ]
    );

    let lib = provider.resolve_candidates(
        ResourceKind::Library,
        "https://libraries.minecraft.net/com/mojang/brigadier/1.0.18/brigadier-1.0.18.jar",
    )?;
    assert_eq!(
        lib,
        vec![
            "https://bmclapi2.bangbang93.com/maven/com/mojang/brigadier/1.0.18/brigadier-1.0.18.jar",
            "https://libraries.minecraft.net/com/mojang/brigadier/1.0.18/brigadier-1.0.18.jar",
        ]
    );

    let ali = provider.resolve_candidates(
        ResourceKind::AuthlibInjector,
        "https://authlib-injector.yushi.moe/artifact/latest.json",
    )?;
    assert_eq!(
        ali,
        vec![
            "https://bmclapi2.bangbang93.com/mirrors/authlib-injector/artifact/latest.json",
            "https://authlib-injector.yushi.moe/artifact/latest.json",
        ]
    );
    Ok(())
}

#[test]
fn official_only_policy_keeps_single_url() -> Result<()> {
    let provider = DefaultMirrorProvider::new(MirrorPolicy::OfficialOnly);
    let urls = provider.resolve_candidates(
        ResourceKind::ClientData,
        "https://piston-data.mojang.com/v1/objects/abc/client.jar",
    )?;
    assert_eq!(
        urls,
        vec!["https://piston-data.mojang.com/v1/objects/abc/client.jar"]
    );
    Ok(())
}

#[test]
fn forge_metadata_routes_to_bmclapi_with_official_fallback() -> Result<()> {
    let auto = DefaultMirrorProvider::new(MirrorPolicy::Auto);
    let official =
        "https://files.minecraftforge.net/net/minecraftforge/forge/maven-metadata.json#1.20.1";
    let candidates = auto.resolve_candidates(ResourceKind::LoaderMetadata, official)?;
    assert_eq!(
        candidates,
        vec![
            "https://bmclapi2.bangbang93.com/forge/minecraft/1.20.1",
            official,
        ]
    );

    let bmcl_only = DefaultMirrorProvider::new(MirrorPolicy::BmclapiOnly);
    assert_eq!(
        bmcl_only.resolve_candidates(ResourceKind::LoaderMetadata, official)?,
        vec!["https://bmclapi2.bangbang93.com/forge/minecraft/1.20.1"]
    );

    let official_only = DefaultMirrorProvider::new(MirrorPolicy::OfficialOnly);
    assert_eq!(
        official_only.resolve_candidates(ResourceKind::LoaderMetadata, official)?,
        vec![official]
    );

    let custom = DefaultMirrorProvider::new(MirrorPolicy::Custom {
        base_url: "https://mirror.example.com/".to_owned(),
        fallback_official: true,
    });
    assert_eq!(
        custom.resolve_candidates(ResourceKind::LoaderMetadata, official)?,
        vec![
            "https://mirror.example.com/forge/minecraft/1.20.1",
            official,
        ]
    );

    let no_fragment =
        "https://files.minecraftforge.net/net/minecraftforge/forge/maven-metadata.json";
    assert_eq!(
        auto.resolve_candidates(ResourceKind::LoaderMetadata, no_fragment)?,
        vec![no_fragment]
    );

    let of_meta = "https://bmclapi2.bangbang93.com/optifine/1.20.1";
    assert_eq!(
        custom.resolve_candidates(ResourceKind::LoaderMetadata, of_meta)?,
        vec!["https://mirror.example.com/optifine/1.20.1", of_meta]
    );
    assert_eq!(
        official_only.resolve_candidates(ResourceKind::LoaderMetadata, of_meta)?,
        vec![of_meta]
    );
    let of_jar = "https://bmclapi2.bangbang93.com/optifine/1.20.1/HD_U/I7";
    assert_eq!(
        custom.resolve_candidates(ResourceKind::Library, of_jar)?,
        vec!["https://mirror.example.com/optifine/1.20.1/HD_U/I7", of_jar]
    );
    Ok(())
}
