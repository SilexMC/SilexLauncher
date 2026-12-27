//! Yggdrasil / Authlib-Injector 外置皮肤查询与上传接口实现。

use reqwest::StatusCode;
use reqwest::multipart::{Form, Part};
use uuid::Uuid;

use super::{RemoteCape, RemoteProfileSkins, ensure_success_status};
use crate::error::{CoreError, Result};
use crate::skin::model::SkinModelVariant;

/// 从 Yggdrasil / Authlib-Injector `sessionserver` 解析角色皮肤与披风元数据。
pub async fn fetch_yggdrasil_profile_skins(
    client: &reqwest::Client,
    api_root: &str,
    profile_uuid: Uuid,
) -> Result<RemoteProfileSkins> {
    let url = format!(
        "{}/sessionserver/session/minecraft/profile/{}",
        api_root.trim_end_matches('/'),
        profile_uuid.simple()
    );
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|err| CoreError::Mirror {
            url: url.clone(),
            detail: err.to_string(),
        })?;
    ensure_success_status(&resp, &url)?;

    let body: serde_json::Value = resp
        .json()
        .await
        .map_err(|err| CoreError::InvalidMetadata {
            detail: format!("failed to parse yggdrasil profile json: {err}"),
        })?;

    let Some(props) = body.get("properties").and_then(|v| v.as_array()) else {
        return Ok(RemoteProfileSkins {
            skin_url: None,
            skin_variant: SkinModelVariant::Classic,
            capes: Vec::new(),
            uploadable_skin: false,
        });
    };

    let uploadable_skin = parse_uploadable_skin(props);

    let Some(encoded) = props.iter().find_map(|prop| {
        let is_textures = prop.get("name").and_then(|n| n.as_str()) == Some("textures");
        is_textures
            .then(|| prop.get("value").and_then(|v| v.as_str()))
            .flatten()
    }) else {
        return Ok(RemoteProfileSkins {
            skin_url: None,
            skin_variant: SkinModelVariant::Classic,
            capes: Vec::new(),
            uploadable_skin,
        });
    };

    let decoded = decode_base64(encoded).ok_or_else(|| CoreError::InvalidMetadata {
        detail: "invalid base64 in yggdrasil textures property".to_string(),
    })?;
    let textures_json: serde_json::Value =
        serde_json::from_slice(&decoded).map_err(|err| CoreError::InvalidMetadata {
            detail: format!("invalid json in yggdrasil textures payload: {err}"),
        })?;

    let skin_url = textures_json
        .pointer("/textures/SKIN/url")
        .and_then(|v| v.as_str())
        .map(str::to_owned);
    let skin_variant = match textures_json
        .pointer("/textures/SKIN/metadata/model")
        .and_then(|v| v.as_str())
    {
        Some(m) if m.eq_ignore_ascii_case("slim") => SkinModelVariant::Slim,
        _ => SkinModelVariant::Classic,
    };

    let mut capes = Vec::new();
    if let Some(cape_url) = textures_json
        .pointer("/textures/CAPE/url")
        .and_then(|v| v.as_str())
    {
        capes.push(RemoteCape {
            id: None,
            alias: "Cape".to_string(),
            url: cape_url.to_owned(),
            active: true,
        });
    }

    Ok(RemoteProfileSkins {
        skin_url,
        skin_variant,
        capes,
        uploadable_skin,
    })
}

/// 向 Yggdrasil / Authlib-Injector 认证服务器上传皮肤（`PUT /api/user/profile/<uuid>/skin`）。
pub async fn upload_yggdrasil_skin(
    client: &reqwest::Client,
    api_root: &str,
    profile_uuid: Uuid,
    access_token: &str,
    png_bytes: Vec<u8>,
    variant: SkinModelVariant,
) -> Result<()> {
    let url = format!(
        "{}/api/user/profile/{}/skin",
        api_root.trim_end_matches('/'),
        profile_uuid.simple()
    );
    let model = match variant {
        SkinModelVariant::Classic => "",
        SkinModelVariant::Slim => "slim",
    };
    let file_part = Part::bytes(png_bytes)
        .file_name("skin.png")
        .mime_str("image/png")
        .map_err(|err| CoreError::InvalidConfig {
            detail: err.to_string(),
        })?;
    let form = Form::new().text("model", model).part("file", file_part);

    let resp = client
        .put(&url)
        .bearer_auth(access_token)
        .multipart(form)
        .send()
        .await
        .map_err(|err| CoreError::Mirror {
            url: url.clone(),
            detail: err.to_string(),
        })?;
    if matches!(
        resp.status(),
        StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED | StatusCode::NOT_IMPLEMENTED
    ) {
        return Err(CoreError::SkinUploadUnsupported {
            server: api_root.trim_end_matches('/').to_string(),
        });
    }
    ensure_success_status(&resp, &url)
}

/// 根据 Authlib-Injector 规范解析角色属性中的 `uploadableTextures` 字段，
/// 仅当包含 `skin` 时服务端才支持 `PUT /api/user/profile/<uuid>/skin`。
fn parse_uploadable_skin(props: &[serde_json::Value]) -> bool {
    props.iter().any(|prop| {
        prop.get("name").and_then(|n| n.as_str()) == Some("uploadableTextures")
            && prop
                .get("value")
                .and_then(|v| v.as_str())
                .is_some_and(|val| {
                    val.split(',')
                        .any(|item| item.trim().eq_ignore_ascii_case("skin"))
                })
    })
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() {
        return Some(Vec::new());
    }
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for chunk in clean.chunks(4) {
        if chunk.len() < 2 {
            return None;
        }
        let val = |b: u8| -> Option<u8> {
            match b {
                b'A'..=b'Z' => Some(b - b'A'),
                b'a'..=b'z' => Some(b - b'a' + 26),
                b'0'..=b'9' => Some(b - b'0' + 52),
                b'+' => Some(62),
                b'/' => Some(63),
                _ => None,
            }
        };
        let b0 = val(chunk[0])?;
        let b1 = val(chunk[1])?;
        out.push((b0 << 2) | (b1 >> 4));
        if chunk.len() > 2 && chunk[2] != b'=' {
            let b2 = val(chunk[2])?;
            out.push((b1 << 4) | (b2 >> 2));
            if chunk.len() > 3 && chunk[3] != b'=' {
                let b3 = val(chunk[3])?;
                out.push((b2 << 6) | b3);
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::parse_uploadable_skin;

    #[test]
    fn parses_uploadable_textures_according_to_authlib_injector_spec() {
        let both = vec![json!({ "name": "uploadableTextures", "value": "skin,cape" })];
        assert!(parse_uploadable_skin(&both));

        let spaced = vec![json!({ "name": "uploadableTextures", "value": " CAPE , SKIN " })];
        assert!(parse_uploadable_skin(&spaced));

        let cape_only = vec![json!({ "name": "uploadableTextures", "value": "cape" })];
        assert!(!parse_uploadable_skin(&cape_only));

        let absent = vec![json!({ "name": "textures", "value": "eyJ0ZXh0dXJlcyI6e319" })];
        assert!(!parse_uploadable_skin(&absent));

        assert!(!parse_uploadable_skin(&[]));
    }
}
