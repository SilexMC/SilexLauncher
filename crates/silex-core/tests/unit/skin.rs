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
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "069a79f444e94726a5befca90e38aaf5",
            "name": "Notch",
            "skins": [
                {
                    "id": "skin-old",
                    "state": "INACTIVE",
                    "url": "https://textures.minecraft.net/texture/old-skin",
                    "variant": "CLASSIC"
                },
                {
                    "id": "skin-new",
                    "state": "ACTIVE",
                    "url": "https://textures.minecraft.net/texture/new-uploaded-skin",
                    "variant": "CLASSIC"
                }
            ]
        })))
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
    let uploaded_url = upload_microsoft_skin_to(
        &client,
        &server.uri(),
        "test-token",
        png.clone(),
        SkinModelVariant::Classic,
    )
    .await?;
    assert_eq!(
        uploaded_url.as_deref(),
        Some("https://textures.minecraft.net/texture/new-uploaded-skin")
    );

    // 响应体为空或非档案 JSON 时应优雅退化为 Ok(None) 而非报错
    let empty_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/minecraft/profile/skins"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&empty_server)
        .await;
    let empty_url = upload_microsoft_skin_to(
        &client,
        &empty_server.uri(),
        "test-token",
        png,
        SkinModelVariant::Classic,
    )
    .await?;
    assert_eq!(empty_url, None);
    Ok(())
}

fn encode_slim_test_skin_png() -> Vec<u8> {
    let mut pixels = vec![0_u8; 64 * 64 * 4];
    for y in 20..32_u32 {
        for x in 44..47_u32 {
            let idx = ((y * 64 + x) * 4) as usize;
            pixels[idx..idx + 4].copy_from_slice(&[200, 150, 120, 255]);
        }
    }
    for y in 52..64_u32 {
        for x in 36..39_u32 {
            let idx = ((y * 64 + x) * 4) as usize;
            pixels[idx..idx + 4].copy_from_slice(&[200, 150, 120, 255]);
        }
    }
    encode_rgba_png(64, 64, &pixels)
}

#[test]
fn skin_store_auto_detect_variant_and_armor_loadout_persistence() -> Result<()> {
    let paths = make_temp_paths();
    let store = SkinStore::from_paths(&paths);

    // 1. import_png_bytes_auto 自动识别 Classic 与 Slim 皮肤
    let classic_png = encode_test_skin_png();
    let slim_png = encode_slim_test_skin_png();

    let classic_outcome = store.import_png_bytes_auto("Classic Hero", &classic_png)?;
    assert_eq!(classic_outcome.skin.variant, SkinModelVariant::Classic);
    assert!(classic_outcome.skin.armor_loadout.is_none());

    let slim_outcome = store.import_png_bytes_auto("Slim Alex", &slim_png)?;
    assert_eq!(slim_outcome.skin.variant, SkinModelVariant::Slim);

    // 2. import_png_file_auto 从文件自动探测并提取文件名作为默认名称
    let slim_file = paths.data_dir.join("ForestScout.png");
    fs::create_dir_all(&paths.data_dir).unwrap();
    fs::write(&slim_file, &slim_png).unwrap();
    let file_outcome = store.import_png_file_auto(&slim_file)?;
    assert_eq!(file_outcome.skin.name, "ForestScout");
    assert_eq!(file_outcome.skin.variant, SkinModelVariant::Slim);

    // 3. set_armor_loadout 持久化后重新 load_skins 完整恢复
    let loadout = SavedArmorLoadout {
        slots: [
            SavedArmorSlot {
                material_id: Some("diamond".to_string()),
                trim_pattern_id: Some("silence".to_string()),
                trim_material_id: Some("amethyst".to_string()),
                leather_color: None,
                enchanted: true,
            },
            SavedArmorSlot {
                material_id: Some("leather".to_string()),
                trim_pattern_id: None,
                trim_material_id: None,
                leather_color: Some([180, 64, 96]),
                enchanted: false,
            },
            SavedArmorSlot::default(),
            SavedArmorSlot {
                material_id: Some("netherite".to_string()),
                trim_pattern_id: Some("sentry".to_string()),
                trim_material_id: Some("gold".to_string()),
                leather_color: None,
                enchanted: true,
            },
        ],
    };
    assert!(!loadout.is_empty());
    assert!(store.set_armor_loadout(slim_outcome.skin.id, Some(loadout.clone()))?);

    let reloaded = store.load_skins()?;
    let restored = reloaded
        .iter()
        .find(|s| s.id == slim_outcome.skin.id)
        .expect("should find slim skin");
    assert_eq!(restored.armor_loadout.as_ref(), Some(&loadout));

    // 4. 设置全空 loadout 自动规范化为 None；不存在的 ID 返回 Ok(false)
    let empty_loadout = SavedArmorLoadout::default();
    assert!(empty_loadout.is_empty());
    assert!(store.set_armor_loadout(slim_outcome.skin.id, Some(empty_loadout))?);
    let cleared = store.load_skins()?;
    let cleared_skin = cleared
        .iter()
        .find(|s| s.id == slim_outcome.skin.id)
        .expect("should find slim skin");
    assert!(cleared_skin.armor_loadout.is_none());

    assert!(!store.set_armor_loadout(Uuid::new_v4(), Some(loadout))?);

    // 5. 旧格式无 armor_loadout 字段的 skins.json 正常反序列化兼容
    let legacy_id = Uuid::new_v4();
    let legacy_json = serde_json::json!({
        "version": 1,
        "skins": [{
            "id": legacy_id,
            "name": "Legacy Entry",
            "sha256": "deadbeef",
            "variant": "classic",
            "created_at_ms": 1700000000000_i64
        }]
    });
    fs::write(
        store.index_path(),
        serde_json::to_string_pretty(&legacy_json).unwrap(),
    )
    .unwrap();
    let legacy_skins = store.load_skins()?;
    assert_eq!(legacy_skins.len(), 1);
    assert_eq!(legacy_skins[0].id, legacy_id);
    assert_eq!(legacy_skins[0].name, "Legacy Entry");
    assert!(legacy_skins[0].armor_loadout.is_none());

    drop(fs::remove_dir_all(
        paths.data_dir.parent().unwrap_or(&paths.data_dir),
    ));
    Ok(())
}

#[test]
fn preview_cache_key_tracks_armor_loadout_changes() {
    let base_key = compute_preview_cache_key("abc123", SkinModelVariant::Classic);
    assert_eq!(
        base_key,
        compute_preview_cache_key_with_armor("abc123", SkinModelVariant::Classic, None)
    );
    assert_eq!(
        base_key,
        compute_preview_cache_key_with_armor(
            "abc123",
            SkinModelVariant::Classic,
            Some(&SavedArmorLoadout::default()),
        )
    );

    let mut loadout = SavedArmorLoadout::default();
    loadout.slots[0].material_id = Some("netherite".to_string());
    let armor_key =
        compute_preview_cache_key_with_armor("abc123", SkinModelVariant::Classic, Some(&loadout));
    assert_ne!(base_key, armor_key);

    loadout.slots[0].trim_pattern_id = Some("silence".to_string());
    loadout.slots[0].trim_material_id = Some("amethyst".to_string());
    let trimmed_key =
        compute_preview_cache_key_with_armor("abc123", SkinModelVariant::Classic, Some(&loadout));
    assert_ne!(armor_key, trimmed_key);

    loadout.slots[0].enchanted = true;
    let enchanted_key =
        compute_preview_cache_key_with_armor("abc123", SkinModelVariant::Classic, Some(&loadout));
    assert_ne!(trimmed_key, enchanted_key);
}
