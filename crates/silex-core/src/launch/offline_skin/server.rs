//! 离线模式本地轻量 Yggdrasil 皮肤服务监听与路由分发。
//!
//! 仅监听本机回环地址 `127.0.0.1:<随机空闲端口>`，配合 `authlib-injector`
//! 为离线账号在 Minecraft 游戏内提供自定义皮肤（含 Classic / Slim 变体）注入；
//! 当返回句柄 [`OfflineSkinServer`] 被释放或显式调用 [`OfflineSkinServer::shutdown`] 时自动关闭。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::{CoreError, Result};
use crate::launch::authlib::AuthlibInjectorSpec;
use crate::skin::SkinModelVariant;

use super::protocol::{
    build_profile_json, encode_base64, matches_profile_uuid, read_http_request, write_no_content,
    write_response,
};

/// 单次本机回环连接读写超时。
const IO_TIMEOUT: Duration = Duration::from_secs(5);

/// 离线皮肤服务对外发布的角色与皮肤数据快照。
#[derive(Debug, Clone)]
pub struct OfflineSkinProfile {
    /// 离线游戏角色名。
    pub username: String,
    /// 离线游戏角色 UUID。
    pub profile_uuid: Uuid,
    /// 皮肤原始 PNG 内容的小写 SHA-256 摘要。
    pub skin_sha256: String,
    /// 皮肤原始 PNG 字节。
    pub skin_png_bytes: Arc<Vec<u8>>,
    /// 手臂模型变体（Classic / Slim）。
    pub variant: SkinModelVariant,
}

pub(super) struct ServerState {
    pub(super) profile: OfflineSkinProfile,
    pub(super) api_root: String,
    pub(super) metadata_json: String,
}

/// 运行中的本机回环离线 Yggdrasil 皮肤服务句柄。
///
/// 释放（`Drop`）时自动向后台监听循环发送取消信号并回收端口。
#[derive(Debug)]
pub struct OfflineSkinServer {
    api_root: String,
    prefetched_base64: String,
    cancel: CancellationToken,
}

impl OfflineSkinServer {
    /// 绑定 `127.0.0.1:0` 启动本地离线 Yggdrasil 皮肤服务。
    pub async fn start(profile: OfflineSkinProfile) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|source| CoreError::Io {
                path: PathBuf::from("127.0.0.1:0"),
                source,
            })?;
        let port = listener
            .local_addr()
            .map_err(|source| CoreError::Io {
                path: PathBuf::from("127.0.0.1:0"),
                source,
            })?
            .port();

        let api_root = format!("http://127.0.0.1:{port}");
        let metadata_json = serde_json::to_string(&json!({
            "meta": {
                "serverName": "SilexLauncher Offline",
                "implementationName": "silex-offline-yggdrasil",
                "implementationVersion": env!("CARGO_PKG_VERSION"),
                "feature.no_mojang_namespace": true
            },
            "skinDomains": ["127.0.0.1", "localhost"]
        }))
        .map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to serialize offline yggdrasil metadata: {err}"),
        })?;
        let prefetched_base64 = encode_base64(metadata_json.as_bytes());

        let state = Arc::new(ServerState {
            profile,
            api_root: api_root.clone(),
            metadata_json,
        });
        let cancel = CancellationToken::new();
        let loop_cancel = cancel.clone();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = loop_cancel.cancelled() => break,
                    accepted = listener.accept() => {
                        match accepted {
                            Ok((stream, _)) => {
                                let conn_state = Arc::clone(&state);
                                tokio::spawn(async move {
                                    drop(
                                        tokio::time::timeout(
                                            IO_TIMEOUT,
                                            handle_connection(stream, conn_state),
                                        )
                                        .await,
                                    );
                                });
                            }
                            Err(err) => {
                                tracing::debug!(error = %err, "offline skin server accept error");
                                break;
                            }
                        }
                    }
                }
            }
        });

        Ok(Self {
            api_root,
            prefetched_base64,
            cancel,
        })
    }

    /// 返回本机回环 Yggdrasil API 根地址（形如 `http://127.0.0.1:<port>`）。
    #[must_use]
    pub fn api_root(&self) -> &str {
        &self.api_root
    }

    /// 返回预取元数据的 Base64 编码（用于 `-Dauthlibinjector.yggdrasil.prefetched`）。
    #[must_use]
    pub fn prefetched_base64(&self) -> &str {
        &self.prefetched_base64
    }

    /// 构造指向本服务的 `authlib-injector` JVM 注入配置。
    #[must_use]
    pub fn authlib_injector_spec(&self, jar_path: PathBuf) -> AuthlibInjectorSpec {
        AuthlibInjectorSpec {
            jar_path,
            api_root: self.api_root.clone(),
            prefetched_base64: Some(self.prefetched_base64.clone()),
        }
    }

    /// 主动停止本地离线皮肤服务。
    pub fn shutdown(&self) {
        self.cancel.cancel();
    }
}

impl Drop for OfflineSkinServer {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

async fn handle_connection(mut stream: TcpStream, state: Arc<ServerState>) -> std::io::Result<()> {
    let Some((method, target, body)) = read_http_request(&mut stream).await? else {
        return Ok(());
    };
    let path = target.split('?').next().unwrap_or(target.as_str());
    let path_trimmed = path.trim_end_matches('/');

    match (method.as_str(), path_trimmed) {
        ("GET" | "HEAD", "") => {
            write_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                if method == "HEAD" {
                    &[]
                } else {
                    state.metadata_json.as_bytes()
                },
            )
            .await
        }
        ("GET", p) if p.starts_with("/sessionserver/session/minecraft/profile/") => {
            let raw_id = p.trim_start_matches("/sessionserver/session/minecraft/profile/");
            if matches_profile_uuid(raw_id, state.profile.profile_uuid) {
                let payload = build_profile_json(&state);
                write_response(
                    &mut stream,
                    "200 OK",
                    "application/json; charset=utf-8",
                    payload.as_bytes(),
                )
                .await
            } else {
                write_no_content(&mut stream).await
            }
        }
        ("GET", p) if p.starts_with("/api/users/profiles/minecraft/") => {
            let requested = p.trim_start_matches("/api/users/profiles/minecraft/");
            if requested.eq_ignore_ascii_case(&state.profile.username) {
                let payload = json!({
                    "id": state.profile.profile_uuid.simple().to_string(),
                    "name": state.profile.username,
                })
                .to_string();
                write_response(
                    &mut stream,
                    "200 OK",
                    "application/json; charset=utf-8",
                    payload.as_bytes(),
                )
                .await
            } else {
                write_no_content(&mut stream).await
            }
        }
        ("POST", "/api/profiles/minecraft") => {
            let names: Vec<String> = serde_json::from_slice(&body).unwrap_or_default();
            let matched = names
                .iter()
                .any(|n| n.eq_ignore_ascii_case(&state.profile.username));
            let payload = if matched {
                json!([{
                    "id": state.profile.profile_uuid.simple().to_string(),
                    "name": state.profile.username,
                }])
                .to_string()
            } else {
                "[]".to_string()
            };
            write_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                payload.as_bytes(),
            )
            .await
        }
        ("GET", p) if p.starts_with("/textures/") => {
            let filename = p.trim_start_matches("/textures/");
            let expected = format!("{}.png", state.profile.skin_sha256);
            if filename == expected {
                write_response(
                    &mut stream,
                    "200 OK",
                    "image/png",
                    &state.profile.skin_png_bytes,
                )
                .await
            } else {
                write_response(&mut stream, "404 Not Found", "text/plain", b"Not Found").await
            }
        }
        ("POST", "/sessionserver/session/minecraft/join")
        | ("GET", "/sessionserver/session/minecraft/hasJoined") => {
            write_no_content(&mut stream).await
        }
        _ => write_response(&mut stream, "404 Not Found", "text/plain", b"Not Found").await,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/launch/offline_skin/server.rs"]
mod tests;
