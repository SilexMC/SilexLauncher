//! Modrinth 社区图标 L1 LRU 缓存单元测试。

use super::*;

fn dummy_image(seed: u8) -> CachedIcon {
    CachedIcon::new(
        Arc::new(Image::from_bytes(ImageFormat::Webp, vec![seed; 8])),
        false,
    )
}

#[test]
fn lru_evicts_least_recently_used_entry() {
    let mut cache = IconLruCache::new(2);
    cache.insert("https://a.test/1.png".to_owned(), dummy_image(1));
    cache.insert("https://a.test/2.png".to_owned(), dummy_image(2));

    // Touch entry 1 so entry 2 becomes least recently used.
    assert!(cache.get("https://a.test/1.png").is_some());

    cache.insert("https://a.test/3.png".to_owned(), dummy_image(3));
    assert_eq!(cache.len(), 2);
    assert!(cache.contains("https://a.test/1.png"));
    assert!(!cache.contains("https://a.test/2.png"));
    assert!(cache.contains("https://a.test/3.png"));
}

#[test]
fn lru_clear_empties_entries() {
    let mut cache = IconLruCache::new(4);
    cache.insert("https://a.test/1.png".to_owned(), dummy_image(1));
    assert_eq!(cache.len(), 1);
    cache.clear();
    assert_eq!(cache.len(), 0);
    assert!(cache.get("https://a.test/1.png").is_none());
}
