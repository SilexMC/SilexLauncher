//! Modrinth 社区图标 L1 LRU 缓存单元测试（含淘汰、替换与清空回收语义）。

use std::sync::Arc;

use gpui_kit::{Image, ImageFormat};
use silex_app::test_support::features::community::{CachedIcon, IconLruCache};

fn dummy_image(seed: u8) -> CachedIcon {
    CachedIcon::new(
        Arc::new(Image::from_bytes(ImageFormat::Webp, vec![seed; 8])),
        false,
    )
}

#[test]
fn lru_evicts_least_recently_used_entry_and_returns_evicted_icon() {
    let mut cache = IconLruCache::new(2);
    assert!(
        cache
            .insert("https://a.test/1.png".to_owned(), dummy_image(1))
            .is_none()
    );
    assert!(
        cache
            .insert("https://a.test/2.png".to_owned(), dummy_image(2))
            .is_none()
    );

    // Touch entry 1 so entry 2 becomes least recently used.
    assert!(cache.get("https://a.test/1.png").is_some());

    let evicted = cache.insert("https://a.test/3.png".to_owned(), dummy_image(3));
    assert_eq!(
        evicted.map(|icon| icon.image.bytes().to_vec()),
        Some(vec![2u8; 8])
    );
    assert_eq!(cache.len(), 2);
    assert!(cache.contains("https://a.test/1.png"));
    assert!(!cache.contains("https://a.test/2.png"));
    assert!(cache.contains("https://a.test/3.png"));
}

#[test]
fn lru_replace_same_key_returns_old_icon_without_evicting_others() {
    let mut cache = IconLruCache::new(2);
    assert!(
        cache
            .insert("https://a.test/1.png".to_owned(), dummy_image(1))
            .is_none()
    );
    assert!(
        cache
            .insert("https://a.test/2.png".to_owned(), dummy_image(2))
            .is_none()
    );

    let replaced = cache.insert("https://a.test/1.png".to_owned(), dummy_image(9));
    assert_eq!(
        replaced.map(|icon| icon.image.bytes().to_vec()),
        Some(vec![1u8; 8])
    );
    assert_eq!(cache.len(), 2);
    assert!(cache.contains("https://a.test/2.png"));
    assert_eq!(
        cache
            .get("https://a.test/1.png")
            .map(|icon| icon.image.bytes().to_vec()),
        Some(vec![9u8; 8])
    );
}

#[test]
fn lru_clear_empties_entries_and_returns_all_removed_icons() {
    let mut cache = IconLruCache::new(4);
    assert!(
        cache
            .insert("https://a.test/1.png".to_owned(), dummy_image(1))
            .is_none()
    );
    assert!(
        cache
            .insert("https://a.test/2.png".to_owned(), dummy_image(2))
            .is_none()
    );
    assert_eq!(cache.len(), 2);

    let removed = cache.clear();
    assert_eq!(removed.len(), 2);
    assert_eq!(cache.len(), 0);
    assert!(cache.get("https://a.test/1.png").is_none());
    assert!(cache.get("https://a.test/2.png").is_none());
}
