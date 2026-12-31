//! Mojang / Microsoft 官方 Minecraft Services 皮肤与披风接口实现。

use reqwest::multipart::{Form, Part};
use serde::Deserialize;

use super::dispatch::{RemoteCape, RemoteProfileSkins, ensure_success_status};
use crate::error::{CoreError, Result};
use crate::skin::model::SkinModelVariant;

/// Mojang Minecraft Services 官方档案与皮肤接口基地址。
pub const MOJANG_SERVICES_BASE_URL: &str = "https://api.minecraftservices.com";

/// 从指定 Mojang Services 基地址拉取正版账号皮肤与披风（便于测试注入 mock 地址）。
pub async fn fetch_microsoft_profile_skins_from(
    client: &reqwest::Client,
    base_url: &str,
    access_token: &str,
) -> Result<RemoteProfileSkins> {
    let url = format!("{}/minecraft/profile", base_url.trim_end_matches('/'));
    let resp = match client.get(&url).bearer_auth(access_token).send().await {
        Ok(resp) => resp,
        Err(err) => {
            return Err(CoreError::Mirror {
                url,
                detail: err.to_string(),
            });
        }
    };
    ensure_success_status(&resp, &url)?;

    let mut profile: MojangProfileResponse =
        resp.json()
            .await
            .map_err(|err| CoreError::InvalidMetadata {
                detail: format!("failed to parse mojang profile skins: {err}"),
            })?;

    let (skin_url, skin_variant) = extract_active_skin(&mut profile.skins);

    let capes = profile
        .capes
        .into_iter()
        .map(|cape| RemoteCape {
            id: Some(cape.id),
            alias: cape.alias,
            url: cape.url,
            active: cape.state.eq_ignore_ascii_case("ACTIVE"),
        })
        .collect();

    Ok(RemoteProfileSkins {
        skin_url,
        skin_variant,
        capes,
        uploadable_skin: true,
    })
}

/// 向指定 Mojang Services 基地址上传正版皮肤（`POST /minecraft/profile/skins`）。
///
/// 上传成功时尽力从响应体 `MojangProfileResponse` 中提取最新激活皮肤的 URL；
/// 若服务端返回空体或无法解析为档案 JSON，则退化返回 `Ok(None)` 而非报错。
pub async fn upload_microsoft_skin_to(
    client: &reqwest::Client,
    base_url: &str,
    access_token: &str,
    png_bytes: Vec<u8>,
    variant: SkinModelVariant,
) -> Result<Option<String>> {
    let url = format!("{}/minecraft/profile/skins", base_url.trim_end_matches('/'));
    let file_part = Part::bytes(png_bytes)
        .file_name("skin.png")
        .mime_str("image/png")
        .map_err(|err| CoreError::InvalidConfig {
            detail: err.to_string(),
        })?;
    let form = Form::new()
        .text("variant", variant.as_str().to_string())
        .part("file", file_part);

    let resp = match client
        .post(&url)
        .bearer_auth(access_token)
        .multipart(form)
        .send()
        .await
    {
        Ok(resp) => resp,
        Err(err) => {
            return Err(CoreError::Mirror {
                url,
                detail: err.to_string(),
            });
        }
    };
    ensure_success_status(&resp, &url)?;

    let body_bytes = match resp.bytes().await {
        Ok(bytes) if !bytes.is_empty() => bytes,
        _ => return Ok(None),
    };
    let Ok(mut profile) = serde_json::from_slice::<MojangProfileResponse>(&body_bytes) else {
        return Ok(None);
    };
    let (skin_url, _) = extract_active_skin(&mut profile.skins);
    Ok(skin_url.filter(|u| !u.trim().is_empty()))
}

/// 从 Mojang 皮肤列表中提取当前 `ACTIVE`（若无则取首项）皮肤 URL 与模型变体。
fn extract_active_skin(skins: &mut Vec<MojangSkinEntry>) -> (Option<String>, SkinModelVariant) {
    let active_skin = skins
        .iter()
        .position(|s| s.state.eq_ignore_ascii_case("ACTIVE"))
        .or_else(|| (!skins.is_empty()).then_some(0))
        .map(|idx| skins.swap_remove(idx));

    match active_skin {
        Some(skin) => {
            let variant = if skin.variant.eq_ignore_ascii_case("SLIM") {
                SkinModelVariant::Slim
            } else {
                SkinModelVariant::Classic
            };
            (Some(skin.url), variant)
        }
        None => (None, SkinModelVariant::Classic),
    }
}

/// 切换或隐藏正版账号的激活披风（`cape_id = Some(id)` 装备，`None` 隐藏）。
pub async fn set_microsoft_active_cape(
    client: &reqwest::Client,
    access_token: &str,
    cape_id: Option<&str>,
) -> Result<()> {
    set_microsoft_active_cape_at(client, MOJANG_SERVICES_BASE_URL, access_token, cape_id).await
}

/// 向指定 Mojang Services 基地址切换或隐藏正版披风。
pub async fn set_microsoft_active_cape_at(
    client: &reqwest::Client,
    base_url: &str,
    access_token: &str,
    cape_id: Option<&str>,
) -> Result<()> {
    let url = format!(
        "{}/minecraft/profile/capes/active",
        base_url.trim_end_matches('/')
    );
    let req = match cape_id {
        Some(id) => client
            .put(&url)
            .bearer_auth(access_token)
            .json(&serde_json::json!({ "capeId": id })),
        None => client.delete(&url).bearer_auth(access_token),
    };

    let resp = match req.send().await {
        Ok(resp) => resp,
        Err(err) => {
            return Err(CoreError::Mirror {
                url,
                detail: err.to_string(),
            });
        }
    };
    ensure_success_status(&resp, &url)
}

#[derive(Debug, Deserialize)]
struct MojangProfileResponse {
    #[serde(default)]
    skins: Vec<MojangSkinEntry>,
    #[serde(default)]
    capes: Vec<MojangCapeEntry>,
}

#[derive(Debug, Deserialize)]
struct MojangSkinEntry {
    #[serde(default)]
    state: String,
    url: String,
    #[serde(default)]
    variant: String,
}

#[derive(Debug, Deserialize)]
struct MojangCapeEntry {
    id: String,
    #[serde(default)]
    state: String,
    url: String,
    #[serde(default)]
    alias: String,
}
