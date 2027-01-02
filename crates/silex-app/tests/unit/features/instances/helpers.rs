//! 实例辅助纯函数白盒单元测试（重名副本默认名称递增）。

use super::suggest_unique_duplicate_name;

#[test]
fn suggest_unique_duplicate_name_returns_base_when_unused() {
    let existing = ["1.21.1", "Fabric 1.21.4"];
    assert_eq!(
        suggest_unique_duplicate_name("1.21.1 副本", &existing),
        "1.21.1 副本"
    );
}

#[test]
fn suggest_unique_duplicate_name_increments_sequentially_on_conflict() {
    let existing = ["1.21.1", "1.21.1 副本"];
    assert_eq!(
        suggest_unique_duplicate_name("1.21.1 副本", &existing),
        "1.21.1 副本 2"
    );

    let existing_more = ["1.21.1", "1.21.1 副本", "1.21.1 副本 2", "1.21.1 副本 3"];
    assert_eq!(
        suggest_unique_duplicate_name("1.21.1 副本", &existing_more),
        "1.21.1 副本 4"
    );
}

#[test]
fn suggest_unique_duplicate_name_trims_whitespace_and_fills_gaps() {
    let existing = ["  1.21.1 副本  ", "1.21.1 副本 3"];
    assert_eq!(
        suggest_unique_duplicate_name("  1.21.1 副本 ", &existing),
        "1.21.1 副本 2"
    );
}
