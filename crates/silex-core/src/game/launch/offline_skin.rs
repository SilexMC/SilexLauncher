//! 离线模式本地轻量 Yggdrasil 皮肤服务。
//!
//! 仅监听本机回环地址 `127.0.0.1:<随机空闲端口>`，配合 `authlib-injector`
//! 为离线账号在 Minecraft 游戏内提供自定义皮肤（含 Classic / Slim 变体）注入；
//! 当返回句柄 [`OfflineSkinServer`] 被释放或显式调用 [`OfflineSkinServer::shutdown`] 时自动关闭。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::{CoreError, Result};
use crate::game::launch::authlib::AuthlibInjectorSpec;
use crate::skin::SkinModelVariant;

/// 单次 HTTP 请求头/体最大读取字节数（防异常请求占满内存）。
const MAX_HTTP_BYTES: usize = 16 * 1024;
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

#[derive(Clone)]
struct ServerState {
    profile: OfflineSkinProfile,
    api_root: String,
    metadata_json: Arc<String>,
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

        let state = ServerState {
            profile,
            api_root: api_root.clone(),
            metadata_json: Arc::new(metadata_json),
        };
        let cancel = CancellationToken::new();
        let loop_cancel = cancel.clone();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = loop_cancel.cancelled() => break,
                    accepted = listener.accept() => {
                        match accepted {
                            Ok((stream, _)) => {
                                let conn_state = state.clone();
                                tokio::spawn(async move {
                                    let _ = tokio::time::timeout(
                                        IO_TIMEOUT,
                                        handle_connection(stream, conn_state),
                                    )
                                    .await;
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

async fn handle_connection(mut stream: TcpStream, state: ServerState) -> std::io::Result<()> {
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

fn build_profile_json(state: &ServerState) -> String {
    let simple_uuid = state.profile.profile_uuid.simple().to_string();
    let skin_url = format!(
        "{}/textures/{}.png",
        state.api_root, state.profile.skin_sha256
    );
    let skin_obj = match state.profile.variant {
        SkinModelVariant::Classic => json!({ "url": skin_url }),
        SkinModelVariant::Slim => json!({
            "url": skin_url,
            "metadata": { "model": "slim" }
        }),
    };
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0);
    let textures_payload = json!({
        "timestamp": timestamp,
        "profileId": simple_uuid,
        "profileName": state.profile.username,
        "textures": {
            "SKIN": skin_obj
        }
    })
    .to_string();

    json!({
        "id": simple_uuid,
        "name": state.profile.username,
        "properties": [
            {
                "name": "textures",
                "value": encode_base64(textures_payload.as_bytes())
            }
        ]
    })
    .to_string()
}

fn matches_profile_uuid(raw: &str, expected: Uuid) -> bool {
    Uuid::parse_str(raw).is_ok_and(|parsed| parsed == expected)
}

async fn read_http_request(
    stream: &mut TcpStream,
) -> std::io::Result<Option<(String, String, Vec<u8>)>> {
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 1024];
    let header_end = loop {
        if let Some(pos) = find_header_end(&buf) {
            break pos;
        }
        if buf.len() >= MAX_HTTP_BYTES {
            return Ok(None);
        }
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&tmp[..n]);
    };

    let header_text = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = header_text.lines();
    let Some(request_line) = lines.next() else {
        return Ok(None);
    };
    let mut parts = request_line.split_whitespace();
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else {
        return Ok(None);
    };

    let mut content_length = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
            && let Ok(len) = v.trim().parse::<usize>()
        {
            content_length = len.min(MAX_HTTP_BYTES);
        }
    }

    let body_start = header_end + 4;
    let mut body = buf[body_start..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            break;
        }
        let remaining = content_length - body.len();
        body.extend_from_slice(&tmp[..n.min(remaining)]);
    }
    body.truncate(content_length);

    Ok(Some((method.to_ascii_uppercase(), target.to_owned(), body)))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

async fn write_no_content(stream: &mut TcpStream) -> std::io::Result<()> {
    stream
        .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        .await?;
    stream.flush().await
}

async fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    if !body.is_empty() {
        stream.write_all(body).await?;
    }
    stream.flush().await
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn serves_metadata_profile_and_skin_texture() {
        let uuid = Uuid::new_v4();
        let png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        let server = OfflineSkinServer::start(OfflineSkinProfile {
            username: "PaperKoi".to_string(),
            profile_uuid: uuid,
            skin_sha256: "abcdef0123456789".to_string(),
            skin_png_bytes: Arc::new(png.clone()),
            variant: SkinModelVariant::Slim,
        })
        .await;
        assert!(server.is_ok());
        let Ok(server) = server else { return };

        let client = reqwest::Client::new();

        // 1. Metadata root
        let meta_resp = client.get(server.api_root()).send().await;
        assert!(meta_resp.is_ok());
        let Ok(meta_resp) = meta_resp else { return };
        assert_eq!(meta_resp.status(), reqwest::StatusCode::OK);
        let meta_json: serde_json::Value = meta_resp.json().await.unwrap_or_default();
        assert_eq!(meta_json["skinDomains"], json!(["127.0.0.1", "localhost"]));

        // 2. Session profile
        let profile_url = format!(
            "{}/sessionserver/session/minecraft/profile/{}?unsigned=false",
            server.api_root(),
            uuid.simple()
        );
        let prof_resp = client.get(&profile_url).send().await;
        assert!(prof_resp.is_ok());
        let Ok(prof_resp) = prof_resp else { return };
        assert_eq!(prof_resp.status(), reqwest::StatusCode::OK);
        let prof_json: serde_json::Value = prof_resp.json().await.unwrap_or_default();
        assert_eq!(prof_json["name"], "PaperKoi");
        assert_eq!(prof_json["properties"][0]["name"], "textures");

        // 3. Texture PNG bytes
        let tex_url = format!("{}/textures/abcdef0123456789.png", server.api_root());
        let tex_resp = client.get(&tex_url).send().await;
        assert!(tex_resp.is_ok());
        let Ok(tex_resp) = tex_resp else { return };
        assert_eq!(tex_resp.status(), reqwest::StatusCode::OK);
        let bytes = tex_resp.bytes().await.unwrap_or_default();
        assert_eq!(bytes.as_ref(), png.as_slice());

        // 4. Unknown profile -> 204
        let other_url = format!(
            "{}/sessionserver/session/minecraft/profile/{}",
            server.api_root(),
            Uuid::new_v4().simple()
        );
        let other_resp = client.get(&other_url).send().await;
        assert!(other_resp.is_ok());
        if let Ok(resp) = other_resp {
            assert_eq!(resp.status(), reqwest::StatusCode::NO_CONTENT);
        }
    }
}
