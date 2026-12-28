//! 离线 Yggdrasil HTTP/1.1 请求解析、响应写出与 Base64/JSON 编码辅助。

use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use uuid::Uuid;

use crate::skin::SkinModelVariant;

use super::server::ServerState;

/// 单次 HTTP 请求头/体最大读取字节数（防异常请求占满内存）。
const MAX_HTTP_BYTES: usize = 16 * 1024;

/// 构造 Yggdrasil 角色 `textures` 属性响应 JSON。
pub(super) fn build_profile_json(state: &ServerState) -> String {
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

/// 校验请求路径中的 UUID 字符串是否与目标角色 UUID 匹配。
pub(super) fn matches_profile_uuid(raw: &str, expected: Uuid) -> bool {
    Uuid::parse_str(raw).is_ok_and(|parsed| parsed == expected)
}

/// 读取并解析单次有界 HTTP/1.1 请求（返回方法、请求目标与可选请求体）。
pub(super) async fn read_http_request(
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

/// 写出 `204 No Content` 响应。
pub(super) async fn write_no_content(stream: &mut TcpStream) -> std::io::Result<()> {
    stream
        .write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        .await?;
    stream.flush().await
}

/// 写出带 `Content-Length` 与 `Connection: close` 的 HTTP/1.1 响应。
pub(super) async fn write_response(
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

/// 标准 Base64 编码（无换行，带 `=` 填充）。
pub(super) fn encode_base64(input: &[u8]) -> String {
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
