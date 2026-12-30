//! NBT Modified UTF-8 解码与节点预算防内存放大回归测试。

use silex_core::error::{CoreError, Result};
use silex_core::instance::world::{MAX_NBT_NODES, NbtTag, parse_nbt_bytes};

/// 构造只含单个 `TAG_String` 条目的根复合标签字节流。
fn single_string_nbt(key: &str, raw_value: &[u8]) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.push(10); // root TAG_Compound
    buf.extend_from_slice(&0u16.to_be_bytes());
    buf.push(8); // TAG_String
    buf.extend_from_slice(&(key.len() as u16).to_be_bytes());
    buf.extend_from_slice(key.as_bytes());
    buf.extend_from_slice(&(raw_value.len() as u16).to_be_bytes());
    buf.extend_from_slice(raw_value);
    buf.push(0); // TAG_End
    buf
}

#[test]
fn decodes_mixed_four_byte_utf8_and_modified_utf8_without_loss() -> Result<()> {
    let mut raw = Vec::new();
    // 4-byte UTF-8 character U+1F680
    raw.extend_from_slice("\u{1F680}".as_bytes());
    // Modified UTF-8 NUL
    raw.extend_from_slice(&[0xC0, 0x80]);
    // 4-byte UTF-8 CJK Extension B "𠮷" (U+20BB7)
    raw.extend_from_slice("𠮷".as_bytes());
    // CESU-8 surrogate pair U+10400 (D801 DC00)
    raw.extend_from_slice(&[0xED, 0xA0, 0x81, 0xED, 0xB0, 0x80]);

    let root = parse_nbt_bytes(&single_string_nbt("Mixed", &raw))?;
    assert_eq!(
        root.get("Mixed").and_then(NbtTag::as_str),
        Some("\u{1F680}\0𠮷\u{10400}")
    );
    Ok(())
}

#[test]
fn rejects_illegal_overlong_utf8_sequences_and_lone_surrogates() -> Result<()> {
    let overlong_cases: &[(&str, &[u8])] = &[
        ("overlong2", &[0xC0, 0xAF]),
        ("overlong2_c1", &[0xC1, 0xBF]),
        ("overlong3", &[0xE0, 0x80, 0xAF]),
        ("overlong4", &[0xF0, 0x80, 0x80, 0xAF]),
        ("above_unicode_max", &[0xF4, 0x90, 0x80, 0x80]),
        ("lone_high_surrogate", &[0xED, 0xA0, 0x81]),
        ("lone_low_surrogate", &[0xED, 0xB0, 0x80]),
    ];

    for (label, bytes) in overlong_cases {
        let root = parse_nbt_bytes(&single_string_nbt(label, bytes))?;
        let decoded = root.get(*label).and_then(NbtTag::as_str).unwrap_or("");
        assert!(!decoded.is_empty(), "{label} should emit replacement chars");
        assert!(
            !decoded.contains('/'),
            "{label} must never decode to '/': {decoded:?}"
        );
        assert!(
            decoded.chars().all(|c| c == char::REPLACEMENT_CHARACTER),
            "{label} expected only replacement chars, got {decoded:?}"
        );
    }

    // 非法续字节后紧跟合法 ASCII，应保留后续字符而不 panic。
    let tail_root = parse_nbt_bytes(&single_string_nbt("Tail", &[0xC2, b'A']))?;
    assert_eq!(
        tail_root.get("Tail").and_then(NbtTag::as_str),
        Some("\u{FFFD}A")
    );
    Ok(())
}

#[test]
fn rejects_empty_compound_list_exceeding_max_nbt_nodes() -> Result<()> {
    let mut small = Vec::new();
    small.push(10);
    small.extend_from_slice(&0u16.to_be_bytes());
    small.push(9); // TAG_List
    small.extend_from_slice(&4u16.to_be_bytes());
    small.extend_from_slice(b"List");
    small.push(10); // element TAG_Compound
    small.extend_from_slice(&3i32.to_be_bytes());
    small.extend_from_slice(&[0, 0, 0]);
    small.push(0); // end root
    let ok_root = parse_nbt_bytes(&small)?;
    let list_len = match ok_root.get("List") {
        Some(NbtTag::List(items)) => items.len(),
        _ => 0,
    };
    assert_eq!(list_len, 3);

    let bomb_count = MAX_NBT_NODES + 1;
    let mut bomb = Vec::with_capacity(bomb_count + 16);
    bomb.push(10); // root TAG_Compound
    bomb.extend_from_slice(&0u16.to_be_bytes());
    bomb.push(9); // TAG_List
    bomb.extend_from_slice(&4u16.to_be_bytes());
    bomb.extend_from_slice(b"Bomb");
    bomb.push(10); // element TAG_Compound
    bomb.extend_from_slice(&(bomb_count as i32).to_be_bytes());
    bomb.resize(bomb.len() + bomb_count, 0);
    bomb.push(0); // end root

    assert!(matches!(
        parse_nbt_bytes(&bomb),
        Err(CoreError::InvalidMetadata { .. })
    ));
    Ok(())
}
