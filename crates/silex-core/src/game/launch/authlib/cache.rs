//! `authlib-injector` 本地缓存侧车持久化与离线回退完整性校验辅助。

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use tracing::warn;

use crate::platform::fs::write_text_atomic;
use crate::platform::net::{HashAlgorithm, hash_file};

use super::{
    AUTHLIB_INJECTOR_JAR_FILENAME, AUTHLIB_INJECTOR_META_FILENAME, AuthlibInjectorArtifact,
    AuthlibInjectorChecksums, PreparedAuthlibInjector,
};

/// ZIP 文件魔数（用于离线回退校验缓存 JAR 基础完整性）。
const ZIP_MAGIC: &[u8; 4] = b"PK\x03\x04";

/// 尽力原子写入侧车元数据文件，失败仅记警告而不中断启动。
pub(super) fn persist_sidecar(meta_path: &Path, artifact: &AuthlibInjectorArtifact) {
    match serde_json::to_string(artifact) {
        Ok(json) => {
            if let Err(err) = write_text_atomic(meta_path, &json) {
                warn!(path = %meta_path.display(), error = %err, "写入 authlib-injector 侧车元数据失败");
            }
        }
        Err(err) => {
            warn!(error = %err, "序列化 authlib-injector 侧车元数据失败");
        }
    }
}

/// 离线回退加载本地缓存 JAR；若存在侧车则强制核对 SHA-256，校验失败时拒绝回退。
pub(super) async fn load_cached_fallback(
    cache_dir: &Path,
    official_latest_url: &str,
) -> Option<PreparedAuthlibInjector> {
    let jar_path = cache_dir.join(AUTHLIB_INJECTOR_JAR_FILENAME);
    let meta_path = cache_dir.join(AUTHLIB_INJECTOR_META_FILENAME);
    let jar_probe = jar_path.clone();
    let meta_probe = meta_path.clone();

    let sidecar_state = tokio::task::spawn_blocking(move || {
        if !jar_probe.is_file() || !is_non_empty_zip(&jar_probe) {
            return None;
        }
        if meta_probe.is_file() {
            let raw = fs::read_to_string(&meta_probe).ok()?;
            match AuthlibInjectorArtifact::from_json_str(&raw) {
                Ok(artifact) => Some(Some(artifact)),
                Err(err) => {
                    warn!(path = %meta_probe.display(), error = %err, "authlib-injector 侧车元数据损坏，拒绝离线回退");
                    None
                }
            }
        } else {
            Some(None)
        }
    })
    .await
    .ok()??;

    let actual_sha256 = hash_file(&jar_path, HashAlgorithm::Sha256).await.ok()?;
    if let Some(sidecar) = sidecar_state {
        if actual_sha256 != sidecar.checksums.sha256 {
            warn!(
                path = %jar_path.display(),
                expected = %sidecar.checksums.sha256,
                actual = %actual_sha256,
                "authlib-injector 本地缓存 SHA-256 不匹配，拒绝离线回退"
            );
            return None;
        }
        return Some(PreparedAuthlibInjector {
            jar_path,
            artifact: sidecar,
            downloaded: false,
        });
    }

    Some(PreparedAuthlibInjector {
        jar_path,
        artifact: AuthlibInjectorArtifact {
            build_number: 0,
            version: "cached".to_owned(),
            download_url: official_latest_url.to_owned(),
            checksums: AuthlibInjectorChecksums {
                sha256: actual_sha256,
            },
        },
        downloaded: false,
    })
}

/// 检查文件非空且以 ZIP 魔数 `PK\x03\x04` 开头。
fn is_non_empty_zip(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut header = [0u8; 4];
    file.read_exact(&mut header).is_ok() && &header == ZIP_MAGIC
}
