//! 皮革 16 色染料网格滑移选中环几何坐标白盒单元测试。

use super::{DYE_DOT_SIZE, DYE_GRID_COLS, DYE_RING_PAD, DYE_ROW_GAP, compute_dye_ring_rect};

#[test]
fn dye_ring_centers_align_with_all_16_cells() {
    let expected_ring_size = DYE_DOT_SIZE + DYE_RING_PAD * 2.0;
    assert!((expected_ring_size - 28.0).abs() < f32::EPSILON);

    for inner_w in [200.0_f32, 260.0, 274.0, 312.0] {
        let col_w = inner_w / DYE_GRID_COLS as f32;
        for idx in 0..16 {
            let rect = compute_dye_ring_rect(inner_w, idx);
            let col = idx % DYE_GRID_COLS;
            let row = idx / DYE_GRID_COLS;

            assert!((rect.width - expected_ring_size).abs() < f32::EPSILON);
            assert!((rect.height - expected_ring_size).abs() < f32::EPSILON);

            let cell_center_x = col as f32 * col_w + col_w * 0.5;
            let ring_center_x = rect.left + rect.width * 0.5;
            assert!(
                (ring_center_x - cell_center_x).abs() < 1e-4,
                "inner_w={inner_w}, idx={idx}: ring_center_x={ring_center_x} != cell_center_x={cell_center_x}"
            );

            let dot_center_y =
                DYE_RING_PAD + row as f32 * (DYE_DOT_SIZE + DYE_ROW_GAP) + DYE_DOT_SIZE * 0.5;
            let ring_center_y = rect.top + rect.height * 0.5;
            assert!(
                (ring_center_y - dot_center_y).abs() < 1e-4,
                "inner_w={inner_w}, idx={idx}: ring_center_y={ring_center_y} != dot_center_y={dot_center_y}"
            );
        }
    }
}

#[test]
fn dye_ring_rows_do_not_overlap() {
    let row0 = compute_dye_ring_rect(274.0, 0);
    let row1 = compute_dye_ring_rect(274.0, DYE_GRID_COLS);
    let gap_between_rings = row1.top - (row0.top + row0.height);
    assert!(
        (gap_between_rings - 2.0).abs() < 1e-4,
        "上下两行选中环间距应为 2px，实际为 {gap_between_rings}"
    );
}
