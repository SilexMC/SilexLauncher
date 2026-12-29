//! 离线无损 WebP 皮肤快照导出集成测试。

use silex_skin::{SkinError, SkinVariant, SnapshotConfig, render_skin_snapshot_webp};

use super::fixtures::test_skin;

#[test]
fn renders_lossless_webp_snapshot_with_expected_dimensions() -> Result<(), SkinError> {
    let skin = test_skin(false)?;
    let cfg = SnapshotConfig {
        width: 128,
        height: 176,
        ..SnapshotConfig::default()
    };
    let webp_bytes = render_skin_snapshot_webp(&skin, SkinVariant::Classic, None, &cfg)?;
    assert!(!webp_bytes.is_empty());
    assert_eq!(&webp_bytes[0..4], b"RIFF");
    assert_eq!(&webp_bytes[8..12], b"WEBP");

    let decoded = image::load_from_memory(&webp_bytes)?.into_rgba8();
    assert_eq!(decoded.dimensions(), (128, 176));
    let opaque_pixels = decoded.pixels().filter(|px| px[3] == 255).count();
    assert!(opaque_pixels > 2_000);
    Ok(())
}
