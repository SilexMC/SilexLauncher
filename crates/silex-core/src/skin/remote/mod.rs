//! 正版（Mojang / Microsoft）与外置（Yggdrasil / Authlib-Injector）账号皮肤与披风同步和上传服务。

mod mojang;
mod yggdrasil;

use silex_skin::{CapeTexture, SkinTexture};
use uuid::Uuid;

pub use self::mojang::{
    MOJANG_SERVICES_BASE_URL, fetch_microsoft_profile_skins_from, set_microsoft_active_cape,
    set_microsoft_active_cape_at, upload_microsoft_skin_to,
};
pub use self::yggdrasil::{fetch_yggdrasil_profile_skins, upload_yggdrasil_skin};
use crate::auth::AccountKind;
use crate::error::{CoreError, Result};
use crate::skin::model::SkinModelVariant;

/// 远端账号拥有的一件披风元数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteCape {
    /// 正版披风唯一 ID（Yggdrasil 披风为 `None`）。
    pub id: Option<String>,
    /// 披风展示名称（如 `"Migrator"`、`"Vanilla"` 或 `"Cape"`）。
    pub alias: String,
    /// 披风 PNG 纹理下载地址。
    pub url: String,
    /// 当前是否处于装备激活状态。
    pub active: bool,
}

/// 远端账号当前激活的皮肤与披风元数据快照。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteProfileSkins {
    /// 当前激活皮肤纹理 URL（若账号尚未设置皮肤则为 `None`）。
    pub skin_url: Option<String>,
    /// 当前激活皮肤的手臂模型变体。
    pub skin_variant: SkinModelVariant,
    /// 账号拥有的披风列表（包含已激活与未激活）。
    pub capes: Vec<RemoteCape>,
    /// 远端认证服务器是否支持通过 API 直接上传皮肤（正版默认支持，Yggdrasil 依据 `uploadableTextures` 判定）。
    pub uploadable_skin: bool,
}

impl RemoteProfileSkins {
    /// 返回当前处于激活状态的披风（若有）。
    #[must_use]
    pub fn active_cape(&self) -> Option<&RemoteCape> {
        self.capes.iter().find(|cape| cape.active)
    }
}

/// 查询指定账号的远端皮肤与披风信息。
///
/// - 正版账号请求 Mojang `/minecraft/profile`（需要有效 `access_token`）；
/// - 外置账号请求 `<api_root>/sessionserver/session/minecraft/profile/<uuid>`；
/// - 离线账号返回空档案。
pub async fn fetch_remote_profile_skins(
    client: &reqwest::Client,
    kind: &AccountKind,
    profile_uuid: Uuid,
    access_token: Option<&str>,
) -> Result<RemoteProfileSkins> {
    match kind {
        AccountKind::Microsoft => {
            let token = access_token
                .filter(|t| !t.trim().is_empty())
                .ok_or_else(|| CoreError::InvalidConfig {
                    detail: "missing access token for microsoft skin sync".to_string(),
                })?;
            fetch_microsoft_profile_skins_from(client, MOJANG_SERVICES_BASE_URL, token).await
        }
        AccountKind::Yggdrasil { api_root, .. } => {
            fetch_yggdrasil_profile_skins(client, api_root, profile_uuid).await
        }
        AccountKind::Offline => Ok(RemoteProfileSkins {
            skin_url: None,
            skin_variant: SkinModelVariant::Classic,
            capes: Vec::new(),
            uploadable_skin: false,
        }),
    }
}

/// 下载远端原始 PNG 字节流。
pub async fn download_texture_bytes(client: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|err| CoreError::Mirror {
            url: url.to_string(),
            detail: err.to_string(),
        })?;
    ensure_success_status(&resp, url)?;
    let bytes = resp.bytes().await.map_err(|err| CoreError::Mirror {
        url: url.to_string(),
        detail: err.to_string(),
    })?;
    Ok(bytes.to_vec())
}

/// 下载并校验远端披风纹理。
pub async fn download_cape_texture(client: &reqwest::Client, url: &str) -> Result<CapeTexture> {
    let bytes = download_texture_bytes(client, url).await?;
    Ok(CapeTexture::from_image_bytes(&bytes)?)
}

/// 将本地皮肤 PNG 与模型变体上传并应用到当前正版或外置账号。
pub async fn upload_skin_to_account(
    client: &reqwest::Client,
    kind: &AccountKind,
    profile_uuid: Uuid,
    access_token: &str,
    png_bytes: Vec<u8>,
    variant: SkinModelVariant,
) -> Result<()> {
    // 上传前本地严格校验皮肤尺寸，避免发送无效图片
    let _validated = SkinTexture::from_image_bytes(&png_bytes)?;

    match kind {
        AccountKind::Microsoft => {
            upload_microsoft_skin_to(
                client,
                MOJANG_SERVICES_BASE_URL,
                access_token,
                png_bytes,
                variant,
            )
            .await
        }
        AccountKind::Yggdrasil { api_root, .. } => {
            upload_yggdrasil_skin(
                client,
                api_root,
                profile_uuid,
                access_token,
                png_bytes,
                variant,
            )
            .await
        }
        AccountKind::Offline => Err(CoreError::InvalidConfig {
            detail: "offline accounts do not support remote skin upload".to_string(),
        }),
    }
}

pub(super) fn ensure_success_status(resp: &reqwest::Response, url: &str) -> Result<()> {
    if !resp.status().is_success() {
        return Err(CoreError::Mirror {
            url: url.to_string(),
            detail: format!("HTTP {}", resp.status()),
        });
    }
    Ok(())
}
