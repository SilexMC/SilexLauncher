//! `net/{client,hash,mirror}` 单元测试（与生产代码物理分离）。

use std::path::PathBuf;
use std::time::Duration;

use silex_core::config::{AppConfig, LauncherPaths, ProxyConfig};
use silex_core::error::{CoreError, Result};
use silex_core::net::client::redact_proxy_url;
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

#[test]
fn mirror_prefix_rewrite_respects_path_segment_boundaries() -> Result<()> {
    let provider = DefaultMirrorProvider::new(MirrorPolicy::Auto);

    let unchanged_cases = [
        (
            ResourceKind::Library,
            "https://files.minecraftforge.net/maven2/net/example/lib.jar",
        ),
        (
            ResourceKind::Library,
            "https://maven.neoforged.net/releases2/net/example/lib.jar",
        ),
        (
            ResourceKind::LoaderMetadata,
            "https://maven.neoforged.net/api2/v1/versions",
        ),
    ];
    for (kind, url) in unchanged_cases {
        assert_eq!(provider.resolve_candidates(kind, url)?, vec![url]);
    }

    let rewritten_cases = [
        (
            ResourceKind::Library,
            "https://files.minecraftforge.net/maven",
            "https://bmclapi2.bangbang93.com/maven",
        ),
        (
            ResourceKind::Library,
            "https://files.minecraftforge.net/maven?foo=1",
            "https://bmclapi2.bangbang93.com/maven?foo=1",
        ),
        (
            ResourceKind::Library,
            "https://files.minecraftforge.net/maven/net/foo.jar",
            "https://bmclapi2.bangbang93.com/maven/net/foo.jar",
        ),
        (
            ResourceKind::Library,
            "https://maven.neoforged.net/releases",
            "https://bmclapi2.bangbang93.com/maven",
        ),
        (
            ResourceKind::Library,
            "https://maven.neoforged.net/releases?v=1",
            "https://bmclapi2.bangbang93.com/maven?v=1",
        ),
        (
            ResourceKind::LoaderMetadata,
            "https://maven.neoforged.net/api",
            "https://bmclapi2.bangbang93.com/neoforge/meta/api",
        ),
        (
            ResourceKind::LoaderMetadata,
            "https://maven.neoforged.net/api?v=1",
            "https://bmclapi2.bangbang93.com/neoforge/meta/api?v=1",
        ),
        (
            ResourceKind::LoaderMetadata,
            "https://maven.neoforged.net/api/v1/versions",
            "https://bmclapi2.bangbang93.com/neoforge/meta/api/v1/versions",
        ),
    ];
    for (kind, official, mirrored) in rewritten_cases {
        assert_eq!(
            provider.resolve_candidates(kind, official)?,
            vec![mirrored, official]
        );
    }
    Ok(())
}

#[test]
fn custom_mirror_policy_validates_base_url() -> Result<()> {
    let invalid_bases = [
        "",
        "   ",
        "ftp://mirror.example.com",
        "https:///path",
        "https:mirror.example.com",
        "https://mirror.example.com?a=1",
        "https://mirror.example.com#frag",
        "https://mirror.example.com/?",
        "https://mirror.example.com/#",
    ];
    for base in invalid_bases {
        let provider = DefaultMirrorProvider::new(MirrorPolicy::Custom {
            base_url: base.to_owned(),
            fallback_official: true,
        });
        let err = provider.resolve_candidates(
            ResourceKind::VersionMetadata,
            "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json",
        );
        assert!(
            matches!(err, Err(CoreError::InvalidConfig { .. })),
            "expected InvalidConfig for base '{base}', got {err:?}"
        );
    }

    let valid = DefaultMirrorProvider::new(MirrorPolicy::Custom {
        base_url: "https://mirror.example.com/bmclapi/".to_owned(),
        fallback_official: false,
    });
    let forge =
        "https://files.minecraftforge.net/net/minecraftforge/forge/maven-metadata.json#1.20.1";
    assert_eq!(
        valid.resolve_candidates(ResourceKind::LoaderMetadata, forge)?,
        vec!["https://mirror.example.com/bmclapi/forge/minecraft/1.20.1"]
    );
    Ok(())
}

#[test]
fn forge_metadata_rejects_unsafe_minecraft_version() {
    let provider = DefaultMirrorProvider::new(MirrorPolicy::Auto);
    let unsafe_versions = [
        "",
        "   ",
        "..",
        "../1.20.1",
        "1.20.1/../../secret",
        "1.20.1?foo=1",
        "1.20.1&bar=2",
        "1.20.1%2f1",
        "1.20 1",
        "CON",
    ];
    for mc in unsafe_versions {
        let url = format!(
            "https://files.minecraftforge.net/net/minecraftforge/forge/maven-metadata.json#{mc}"
        );
        let err = provider.resolve_candidates(ResourceKind::LoaderMetadata, &url);
        assert!(
            matches!(err, Err(CoreError::InvalidConfig { .. })),
            "expected InvalidConfig for forge mc '{mc}', got {err:?}"
        );
    }
}

#[test]
fn proxy_url_errors_never_leak_credentials() -> Result<()> {
    assert_eq!(
        redact_proxy_url("http://127.0.0.1:7890"),
        "http://127.0.0.1:7890"
    );
    assert_eq!(
        redact_proxy_url("http://alice:s3cr3t@127.0.0.1:7890"),
        "http://[REDACTED]@127.0.0.1:7890"
    );
    assert_eq!(
        redact_proxy_url("http://alice:p@ssw0rd@127.0.0.1:99999/foo"),
        "http://[REDACTED]@127.0.0.1:99999/foo"
    );

    let secret_cases = [
        ("ftp://alice:s3cr3t@127.0.0.1:21", "alice", "s3cr3t"),
        ("http://alice:s3cr3t@127.0.0.1:99999", "alice", "s3cr3t"),
        ("http://alice:s3cr3t@/path", "alice", "s3cr3t"),
        (
            "http://alice:p@ssw0rd@127.0.0.1:99999/foo",
            "alice",
            "ssw0rd",
        ),
        ("not-a-url alice:s3cr3t@host", "alice", "s3cr3t"),
    ];
    for (raw, user, pass) in secret_cases {
        let redacted = redact_proxy_url(raw);
        assert!(!redacted.contains(user), "redacted leaked user: {redacted}");
        assert!(!redacted.contains(pass), "redacted leaked pass: {redacted}");

        let validate_err = validate_proxy_url(raw);
        match validate_err {
            Err(CoreError::InvalidConfig { detail }) => {
                assert!(!detail.contains(user), "validate leaked user: {detail}");
                assert!(!detail.contains(pass), "validate leaked pass: {detail}");
            }
            other => {
                return Err(CoreError::InvalidConfig {
                    detail: format!("expected InvalidConfig for '{raw}', got {other:?}"),
                });
            }
        }

        let build_err = build_http_client_for_proxy(&ProxyConfig::Custom {
            url: raw.to_owned(),
        });
        match build_err {
            Err(CoreError::InvalidConfig { detail }) => {
                assert!(!detail.contains(user), "build leaked user: {detail}");
                assert!(!detail.contains(pass), "build leaked pass: {detail}");
            }
            other => {
                return Err(CoreError::InvalidConfig {
                    detail: format!("expected InvalidConfig for '{raw}', got {other:?}"),
                });
            }
        }
    }
    Ok(())
}
