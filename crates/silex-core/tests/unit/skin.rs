//! `skin` 模块单元测试（本地存储、离线 WebP 预览缓存与远端接口）。

use std::fs;
use std::io::{Cursor, Write as _};

use flate2::Compression;
use flate2::write::ZlibEncoder;
use silex_skin::SnapshotConfig;
use uuid::Uuid;

use super::*;
use crate::config::LauncherPaths;
use crate::error::Result;

fn make_temp_paths() -> LauncherPaths {
    let dir = std::env::temp_dir().join(format!("silex-skin-core-test-{}", Uuid::new_v4()));
    LauncherPaths::from_root(&dir)
}

fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    fn write_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(chunk_type);
        out.extend_from_slice(data);
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in chunk_type.iter().chain(data.iter()) {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        out.extend_from_slice(&(!crc).to_be_bytes());
    }

    let mut png = Vec::new();
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    write_chunk(&mut png, b"IHDR", &ihdr);

    let stride = (width as usize) * 4;
    let mut raw = Vec::with_capacity((stride + 1) * (height as usize));
    for row in 0..(height as usize) {
        raw.push(0);
        raw.extend_from_slice(&rgba[row * stride..(row + 1) * stride]);
    }
    let mut encoder = ZlibEncoder::new(Cursor::new(Vec::new()), Compression::fast());
    encoder.write_all(&raw).unwrap();
    let compressed = encoder.finish().map(Cursor::into_inner).unwrap_or_default();
    write_chunk(&mut png, b"IDAT", &compressed);
    write_chunk(&mut png, b"IEND", &[]);
    png
}

fn encode_test_skin_png() -> Vec<u8> {
    let mut pixels = vec![0_u8; 64 * 64 * 4];
    for y in 0..64_u32 {
        for x in 0..64_u32 {
            let idx = ((y * 64 + x) * 4) as usize;
            pixels[idx..idx + 4].copy_from_slice(&[40, 150, 165, 255]);
        }
    }
    encode_rgba_png(64, 64, &pixels)
}

#[test]
fn skin_store_import_dedup_variant_delete_and_preview_cache() -> Result<()> {
    let paths = make_temp_paths();
    let store = SkinStore::from_paths(&paths);
    let cache = SkinPreviewCache::from_paths(&paths);

    // 1. 初始加载为空列表
    let initial = store.load_skins()?;
    assert!(initial.is_empty());

    // 2. 导入合法 64x64 PNG 皮肤
    let png = encode_test_skin_png();
    let first = store.import_png_bytes("My Explorer", &png, SkinModelVariant::Classic)?;
    assert!(!first.deduplicated);
    assert_eq!(first.skin.name, "My Explorer");

    // 3. 再次手动导入同内容 PNG 允许新建独立卡片（底层仍复用同一文件），而账号同步接口按内容去重
    let second = store.import_png_bytes("My Explorer Slim", &png, SkinModelVariant::Slim)?;
    assert!(!second.deduplicated);
    assert_ne!(second.skin.id, first.skin.id);
    assert_eq!(second.skin.sha256, first.skin.sha256);

    let synced = store.sync_account_skin_bytes("Synced", &png, SkinModelVariant::Classic)?;
    assert!(synced.deduplicated);
    assert_eq!(synced.skin.sha256, first.skin.sha256);

    // 清理多余测试卡片，保证后续孤立纹理删除测试准确
    assert!(store.delete_skin(second.skin.id)?);
    assert!(store.texture_path(&first.skin.sha256).is_file());

    // 4. 离线生成 WebP 预览图并命中缓存
    let cfg = SnapshotConfig {
        width: 96,
        height: 128,
        ..SnapshotConfig::default()
    };
    let webp_path = cache.ensure_preview(&store, &first.skin, &cfg)?;
    assert!(webp_path.is_file());
    assert_eq!(cache.get_cached(&first.skin), Some(webp_path.clone()));

    // 5. 切换变体后生成新缓存键，清理孤立缓存可回收旧文件
    let updated = store.set_variant(first.skin.id, SkinModelVariant::Slim)?;
    assert!(updated.is_some());
    if let Some(updated_skin) = updated {
        let new_webp = cache.ensure_preview(&store, &updated_skin, &cfg)?;
        assert_ne!(new_webp, webp_path);

        let current_skins = store.load_skins()?;
        let cleaned = cache.cleanup_orphaned(&current_skins)?;
        assert_eq!(cleaned, 1);
        assert!(!webp_path.exists());
        assert!(new_webp.is_file());
    }

    // 6. 删除皮肤成功且孤立纹理文件被清理
    assert!(store.delete_skin(first.skin.id)?);
    assert!(!store.texture_path(&first.skin.sha256).exists());

    drop(fs::remove_dir_all(
        paths.data_dir.parent().unwrap_or(&paths.data_dir),
    ));
    Ok(())
}

#[tokio::test]
async fn mojang_remote_profile_sync_and_skin_upload() -> Result<()> {
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/minecraft/profile"))
        .and(header("authorization", "Bearer test-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "069a79f444e94726a5befca90e38aaf5",
            "name": "Notch",
            "skins": [{
                "id": "skin-1",
                "state": "ACTIVE",
                "url": "https://textures.minecraft.net/texture/demo",
                "variant": "SLIM"
            }],
            "capes": [{
                "id": "cape-migrator",
                "state": "ACTIVE",
                "url": "https://textures.minecraft.net/texture/cape",
                "alias": "Migrator"
            }]
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/minecraft/profile/skins"))
        .and(header("authorization", "Bearer test-token"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;

    let client = reqwest::Client::default();
    let profile = fetch_microsoft_profile_skins_from(&client, &server.uri(), "test-token").await?;
    assert_eq!(
        profile.skin_url.as_deref(),
        Some("https://textures.minecraft.net/texture/demo")
    );
    assert_eq!(profile.skin_variant, SkinModelVariant::Slim);
    assert_eq!(profile.capes.len(), 1);
    assert_eq!(profile.capes[0].alias, "Migrator");
    assert!(profile.capes[0].active);

    let png = encode_test_skin_png();
    upload_microsoft_skin_to(
        &client,
        &server.uri(),
        "test-token",
        png,
        SkinModelVariant::Classic,
    )
    .await?;
    Ok(())
}
