//! 账号皮肤纹理异步拉取、Yggdrasil Profile 回退解析与头像头部裁剪缓存。

use std::sync::Arc;

use gpui_kit::{App, AsyncApp, RenderImage, WeakEntity};
use image::{Frame, RgbaImage};
use silex_core::auth::{AccountKind, AccountSummary};
use silex_core::net::{HttpClientOptions, build_http_client};
use silex_core::skin::SkinStore;
use silex_skin::SkinTexture;
use uuid::Uuid;

use super::{AccountStoreGlobal, AccountStoreState};
use crate::app::AppState;
use crate::infra::runtime::TokioRuntime;

/// 裁剪并放大后的头像边长（px），使用最近邻缩放保持像素边缘锐利。
const AVATAR_SIZE_PX: u32 = 64;

/// 异步拉取尚未缓存皮肤的账号（含已绑定本地皮肤的离线账号，跳过未绑定皮肤的离线账号与本轮已失败账号）。
pub(crate) fn prefetch_account_skins(cx: &mut App) {
    let (accounts_entity, pending): (_, Vec<AccountSummary>) = {
        let accounts = AccountStoreGlobal::entity(cx);
        let state = accounts.read(cx);
        let list = state
            .accounts
            .iter()
            .filter(|acc| {
                !matches!(acc.kind, AccountKind::Offline) || acc.offline_skin_id.is_some()
            })
            .filter(|acc| {
                !state.skin_avatars.contains_key(&acc.record_id)
                    && !state.skin_in_flight.contains(&acc.record_id)
                    && !state.skin_failed.contains(&acc.record_id)
            })
            .cloned()
            .collect();
        (accounts, list)
    };

    if pending.is_empty() {
        return;
    }

    let http_opts = HttpClientOptions::from_app_config(&cx.global::<AppState>().config);
    accounts_entity.update(cx, |state, _| {
        for acc in &pending {
            state.skin_in_flight.insert(acc.record_id);
        }
    });

    for acc in pending {
        let record_id = acc.record_id;
        let is_offline = matches!(acc.kind, AccountKind::Offline);
        let offline_store = if is_offline {
            cx.global::<AppState>()
                .paths
                .as_ref()
                .map(SkinStore::from_paths)
        } else {
            None
        };
        let opts = (!is_offline).then(|| http_opts.clone());
        let Some(task) = TokioRuntime::spawn(cx, async move {
            if is_offline {
                let skin_id = acc.offline_skin_id?;
                let store = offline_store?;
                return tokio::task::spawn_blocking(move || {
                    let skins = store.load_skins().ok()?;
                    let skin = skins.into_iter().find(|s| s.id == skin_id)?;
                    let texture = store.load_texture(&skin).ok()?;
                    let avatar = build_avatar_render_image(&texture)?;
                    Some((None, texture, avatar))
                })
                .await
                .ok()
                .flatten();
            }

            let client = build_http_client(&opts?).ok()?;
            let skin_url = match acc.skin_url {
                Some(url) if !url.trim().is_empty() => url,
                _ => match &acc.kind {
                    AccountKind::Yggdrasil { api_root, .. } => {
                        fetch_yggdrasil_skin_url(&client, api_root, acc.profile_uuid).await?
                    }
                    _ => return None,
                },
            };

            let resp = client.get(&skin_url).send().await.ok()?;
            if !resp.status().is_success() {
                tracing::debug!(
                    status = %resp.status(),
                    url = %skin_url,
                    "failed to download account skin"
                );
                return None;
            }
            let bytes = resp.bytes().await.ok()?;
            let texture = SkinTexture::from_image_bytes(&bytes).ok()?;
            let avatar = build_avatar_render_image(&texture)?;
            Some((Some(skin_url), texture, avatar))
        }) else {
            accounts_entity.update(cx, |state, _| {
                state.skin_in_flight.remove(&record_id);
            });
            continue;
        };

        accounts_entity.update(cx, |_, cx| {
            cx.spawn(
                async move |weak: WeakEntity<AccountStoreState>, cx: &mut AsyncApp| {
                    let outcome = task.await.ok().flatten();
                    drop(weak.update(cx, |state, cx| {
                        state.skin_in_flight.remove(&record_id);
                        match outcome {
                            Some((resolved_url, texture, avatar)) => {
                                state.skin_failed.remove(&record_id);
                                state.skin_textures.insert(record_id, texture);
                                state.skin_avatars.insert(record_id, avatar);
                                if let Some(url) = resolved_url
                                    && let Some(summary) =
                                        state.accounts.iter_mut().find(|a| a.record_id == record_id)
                                    && summary.skin_url.is_none()
                                {
                                    summary.skin_url = Some(url);
                                }
                            }
                            None => {
                                state.skin_failed.insert(record_id);
                            }
                        }
                        cx.notify();
                    }));
                },
            )
            .detach();
        });
    }
}

/// 清理指定账号的皮肤缓存与失败标记（刷新账号后调用以重新拉取）。
pub(crate) fn invalidate_account_skin(cx: &mut App, record_id: Uuid) {
    let accounts = AccountStoreGlobal::entity(cx);
    accounts.update(cx, |state, _| {
        state.skin_avatars.remove(&record_id);
        state.skin_textures.remove(&record_id);
        state.skin_failed.remove(&record_id);
        state.skin_in_flight.remove(&record_id);
    });
}

/// 直接使用本地皮肤 PNG 字节立即更新账号纹理与 64px 头像缓存，并按需同步内存中的 `skin_url`。
///
/// 当 `new_skin_url` 为 `Some(url_opt)` 时同步更新账号摘要中的 `skin_url`；
/// 传入 `None` 时保留现有 `skin_url` 不变。成功解码并刷新缓存后返回 `true`。
pub(crate) fn apply_account_skin_bytes(
    cx: &mut App,
    record_id: Uuid,
    png_bytes: &[u8],
    new_skin_url: Option<Option<String>>,
) -> bool {
    let Ok(texture) = SkinTexture::from_image_bytes(png_bytes) else {
        return false;
    };
    let Some(avatar) = build_avatar_render_image(&texture) else {
        return false;
    };
    let accounts = AccountStoreGlobal::entity(cx);
    accounts.update(cx, |state, cx| {
        state.skin_in_flight.remove(&record_id);
        state.skin_failed.remove(&record_id);
        state.skin_textures.insert(record_id, texture);
        state.skin_avatars.insert(record_id, avatar);
        if let Some(skin_url) = new_skin_url
            && let Some(summary) = state
                .accounts
                .iter_mut()
                .find(|acc| acc.record_id == record_id)
        {
            summary.skin_url = skin_url;
        }
        cx.notify();
    });
    true
}

/// 从 Yggdrasil `sessionserver` 查询角色档案并解析 `textures.SKIN.url`。
async fn fetch_yggdrasil_skin_url(
    client: &reqwest::Client,
    api_root: &str,
    profile_uuid: Uuid,
) -> Option<String> {
    let base = api_root.trim_end_matches('/');
    let url = format!(
        "{base}/sessionserver/session/minecraft/profile/{}",
        profile_uuid.simple()
    );
    let resp = client.get(&url).send().await.ok()?;
    if !resp.status().is_success() {
        tracing::debug!(status = %resp.status(), url = %url, "failed to fetch yggdrasil profile");
        return None;
    }
    let body: serde_json::Value = resp.json().await.ok()?;
    let props = body.get("properties")?.as_array()?;
    let encoded = props.iter().find_map(|prop| {
        (prop.get("name")?.as_str()? == "textures")
            .then(|| prop.get("value")?.as_str())
            .flatten()
    })?;
    let decoded = decode_base64(encoded)?;
    let textures_json: serde_json::Value = serde_json::from_slice(&decoded).ok()?;
    textures_json
        .pointer("/textures/SKIN/url")?
        .as_str()
        .map(str::to_owned)
}

/// 将皮肤正脸（`8..16, 8..16`）与帽子外层（`40..48, 8..16`）合成为锐利的 BGRA `RenderImage`。
fn build_avatar_render_image(tex: &SkinTexture) -> Option<Arc<RenderImage>> {
    let tex_w = tex.width();
    let head_pixels = 8u32;
    let out_size = AVATAR_SIZE_PX;
    let mut bgra = Vec::with_capacity((out_size * out_size * 4) as usize);

    for oy in 0..out_size {
        for ox in 0..out_size {
            let sx = (ox * head_pixels) / out_size;
            let sy = (oy * head_pixels) / out_size;
            let scale = (tex_w / 64).max(1);
            let base = tex.pixel((8 + sx) * scale, (8 + sy) * scale);
            let hat = tex.pixel((40 + sx) * scale, (8 + sy) * scale);
            let [r, g, b, a] = alpha_over(base, hat);
            // GPUI RenderImage 使用 BGRA 字节序
            bgra.extend_from_slice(&[b, g, r, a]);
        }
    }

    let img = RgbaImage::from_raw(out_size, out_size, bgra)?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(img)])))
}

fn alpha_over(dst: [u8; 4], src: [u8; 4]) -> [u8; 4] {
    let sa = f32::from(src[3]) / 255.0;
    let da = f32::from(dst[3]) / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0001 {
        return [0, 0, 0, 0];
    }
    let blend = |sc: u8, dc: u8| -> u8 {
        let v = (f32::from(sc) * sa + f32::from(dc) * da * (1.0 - sa)) / out_a;
        v.round().clamp(0.0, 255.0) as u8
    };
    [
        blend(src[0], dst[0]),
        blend(src[1], dst[1]),
        blend(src[2], dst[2]),
        (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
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
#[path = "../../../tests/unit/features/accounts/skin_cache.rs"]
mod tests;
