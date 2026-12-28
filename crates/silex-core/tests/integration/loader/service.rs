//! `LoaderService` 统一门面测试。

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use silex_core::config::{ProxyConfig, StorageLayout};
use silex_core::error::{CoreError, Result};
use silex_core::instance::LoaderKind;
use silex_core::loader::{
    LoaderInstallEvent, LoaderInstallRequest, LoaderService, OptiFineInstallMode,
    OptiFineInstallOptions,
};
use silex_core::net::{
    DownloaderConfig, MirrorProvider, ResourceKind, build_http_client_for_proxy,
};
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct DirectMirror;

impl MirrorProvider for DirectMirror {
    fn resolve_candidates(&self, _kind: ResourceKind, official_url: &str) -> Result<Vec<String>> {
        Ok(vec![official_url.to_owned()])
    }
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn loader_service_rejects_vanilla_listing() -> Result<()> {
    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let service = LoaderService::new(client, Arc::new(DirectMirror), DownloaderConfig::default())?;
    let err = service
        .list_versions(LoaderKind::Vanilla, "1.20.1", CancellationToken::new())
        .await;
    assert!(matches!(err, Err(CoreError::InvalidConfig { .. })));
    Ok(())
}

#[tokio::test]
async fn loader_service_delegates_optifine_forge_mod_install() -> Result<()> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let root = std::env::temp_dir().join(format!("silex-loader-svc-{nanos}"));
    fs::create_dir_all(&root).map_err(|source| CoreError::Io {
        path: root.clone(),
        source,
    })?;
    let _guard = TempDirGuard(root.clone());
    let layout = StorageLayout::new(&root);
    let mods_dir = root.join("mods");

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/optifine/1.20.1/HD_U/I7"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"svc-of-jar".to_vec()))
        .mount(&server)
        .await;

    let client = build_http_client_for_proxy(&ProxyConfig::Direct)?;
    let service = LoaderService::new(client, Arc::new(DirectMirror), DownloaderConfig::default())?;
    let (of_type, patch) = LoaderService::parse_optifine_version("HD_U_I7")?;
    let opts = OptiFineInstallOptions::for_storage(
        &layout,
        OptiFineInstallMode::ForgeMod {
            mods_dir: mods_dir.clone(),
        },
    )
    .with_api_base_url(server.uri());

    let saw_optifine = Arc::new(AtomicBool::new(false));
    let saw_cb = Arc::clone(&saw_optifine);
    let progress = Arc::new(move |ev: LoaderInstallEvent| {
        if matches!(ev, LoaderInstallEvent::OptiFine(_)) {
            saw_cb.store(true, Ordering::SeqCst);
        }
    });

    let outcome = service
        .install(
            LoaderInstallRequest::OptiFine {
                mc_version: "1.20.1".to_owned(),
                optifine_type: of_type,
                patch,
                options: opts,
            },
            CancellationToken::new(),
            Some(progress),
        )
        .await?;
    assert!(saw_optifine.load(Ordering::SeqCst));
    assert_eq!(outcome.kind, LoaderKind::OptiFine);
    assert_eq!(outcome.loader_version, "HD_U_I7");
    assert!(mods_dir.join("OptiFine_1.20.1_HD_U_I7.jar").is_file());
    Ok(())
}
