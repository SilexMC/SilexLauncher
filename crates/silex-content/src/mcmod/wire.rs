//! MC 百科离线索引的紧凑 Protobuf Varint 解码与字符串 Arena 加载器。

use std::io::Read;

use flate2::read::GzDecoder;

#[cfg(test)]
use super::McModEntry;

/// 内嵌 GZip 压缩的离线 MC 百科索引数据库。
const EMBEDDED_MCMOD_BUF: &[u8] = include_bytes!("../../assets/mcmod.buf");

/// Arena 中的紧凑条目元数据（12 字节，无堆分配）。
#[derive(Clone, Copy)]
pub(super) struct CompactEntry {
    pub(super) wiki_id: u32,
    #[cfg(test)]
    pub(super) name_offset: u32,
    #[cfg(test)]
    pub(super) name_len: u16,
}

/// 排序紧凑索引项：`(slug_offset, slug_len, entry_idx)`。
pub(super) type SlugIndexEntry = (u32, u16, u32);

/// 紧凑型离线 MC 百科索引库（全库仅 4 次堆分配）。
pub(super) struct McModDatabase {
    pub(super) arena: Box<str>,
    pub(super) entries: Box<[CompactEntry]>,
    pub(super) by_modrinth_slug: Box<[SlugIndexEntry]>,
    pub(super) by_curseforge_slug: Box<[SlugIndexEntry]>,
}

impl McModDatabase {
    /// 构造空索引库，作为解压失败时的安全降级。
    fn empty() -> Self {
        Self {
            arena: String::new().into_boxed_str(),
            entries: Vec::new().into_boxed_slice(),
            by_modrinth_slug: Vec::new().into_boxed_slice(),
            by_curseforge_slug: Vec::new().into_boxed_slice(),
        }
    }

    /// 按字节偏移与长度截取 Arena 字符串切片。
    fn slice(&self, offset: u32, len: u16) -> &str {
        arena_slice(&self.arena, offset, len)
    }

    /// 按小写化 slug 查询条目下标（优先 Modrinth，未命中回退 CurseForge）。
    pub(super) fn find_entry_index(&self, key_lower: &str) -> Option<usize> {
        self.binary_search_index(&self.by_modrinth_slug, key_lower)
            .or_else(|| self.binary_search_index(&self.by_curseforge_slug, key_lower))
    }

    fn binary_search_index(&self, index: &[SlugIndexEntry], key_lower: &str) -> Option<usize> {
        let pos = index
            .binary_search_by(|&(off, len, _)| self.slice(off, len).cmp(key_lower))
            .ok()?;
        let entry_idx = index.get(pos)?.2 as usize;
        Some(entry_idx)
    }

    /// 根据条目下标还原对外 [`McModEntry`]。
    #[cfg(test)]
    pub(super) fn entry_at(&self, idx: usize) -> Option<McModEntry> {
        let compact = self.entries.get(idx)?;
        Some(McModEntry {
            wiki_id: compact.wiki_id,
            chinese_name: self.slice(compact.name_offset, compact.name_len).to_owned(),
        })
    }

    /// 根据条目下标直接读取百科数字编号。
    pub(super) fn wiki_id_at(&self, idx: usize) -> Option<u32> {
        self.entries.get(idx).map(|e| e.wiki_id)
    }

    /// 计算 Arena 与各索引表的常驻堆内存字节总数。
    #[cfg(test)]
    pub(super) fn footprint_bytes(&self) -> usize {
        self.arena.len()
            + std::mem::size_of_val(self.entries.as_ref())
            + std::mem::size_of_val(self.by_modrinth_slug.as_ref())
            + std::mem::size_of_val(self.by_curseforge_slug.as_ref())
    }
}

/// 加载并解码内嵌 GZip 压缩的 MC 百科离线索引。
pub(super) fn load_embedded_database() -> McModDatabase {
    load_database(EMBEDDED_MCMOD_BUF)
}

/// 向连续 Arena 追加原文字符串并返回 `(offset, len)`。
fn push_arena_str(arena: &mut String, text: &str) -> Option<(u32, u16)> {
    let offset = u32::try_from(arena.len()).ok()?;
    let len = u16::try_from(text.len()).ok()?;
    arena.push_str(text);
    Some((offset, len))
}

/// 向连续 Arena 追加 ASCII 小写化字符串并返回 `(offset, len)`。
fn push_arena_lower(arena: &mut String, text: &str) -> Option<(u32, u16)> {
    let offset = u32::try_from(arena.len()).ok()?;
    for ch in text.chars() {
        arena.push(ch.to_ascii_lowercase());
    }
    let len = u16::try_from(arena.len().checked_sub(offset as usize)?).ok()?;
    Some((offset, len))
}

fn arena_slice(arena: &str, offset: u32, len: u16) -> &str {
    let start = offset as usize;
    arena
        .get(start..start.saturating_add(usize::from(len)))
        .unwrap_or("")
}

/// 对紧凑索引表按 slug 字典序排序，并去重保留首次出现的 `entry_idx`。
fn sort_and_dedup_index(index: &mut Vec<SlugIndexEntry>, arena: &str) {
    index.sort_unstable_by(|a, b| {
        arena_slice(arena, a.0, a.1)
            .cmp(arena_slice(arena, b.0, b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    index.dedup_by(|later, earlier| {
        arena_slice(arena, earlier.0, earlier.1) == arena_slice(arena, later.0, later.1)
    });
}

fn load_database(gz_bytes: &[u8]) -> McModDatabase {
    let mut raw = Vec::new();
    let mut decoder = GzDecoder::new(gz_bytes);
    if decoder.read_to_end(&mut raw).is_err() {
        return McModDatabase::empty();
    }

    let mut arena = String::with_capacity(raw.len());
    let mut entries = Vec::with_capacity(24_000);
    let mut by_modrinth_slug = Vec::with_capacity(20_000);
    let mut by_curseforge_slug = Vec::with_capacity(24_000);

    let mut cursor = 0usize;
    while cursor < raw.len() {
        let Some((tag, next)) = read_varint(&raw, cursor) else {
            break;
        };
        cursor = next;
        let field_num = tag >> 3;
        let wire_type = (tag & 0x07) as u8;
        if field_num == 1 && wire_type == 2 {
            let Some((slice, after)) = read_length_delimited(&raw, cursor) else {
                break;
            };
            cursor = after;
            if let Some((wiki_id, chinese_name, cf_slug, mr_slug)) = decode_entry(slice) {
                let Ok(entry_idx) = u32::try_from(entries.len()) else {
                    break;
                };
                #[cfg(test)]
                let (name_offset, name_len) = if chinese_name.is_empty() {
                    (0, 0)
                } else {
                    push_arena_str(&mut arena, chinese_name).unwrap_or((0, 0))
                };
                #[cfg(not(test))]
                if !chinese_name.is_empty() {
                    let _ = push_arena_str(&mut arena, chinese_name);
                }
                entries.push(CompactEntry {
                    wiki_id,
                    #[cfg(test)]
                    name_offset,
                    #[cfg(test)]
                    name_len,
                });

                let mr_span = mr_slug.and_then(|s| push_arena_lower(&mut arena, s));
                if let Some((off, len)) = mr_span {
                    by_modrinth_slug.push((off, len, entry_idx));
                }

                if let Some(cf) = cf_slug {
                    // 若 CurseForge slug 与 Modrinth slug 忽略大小写后相同，直接复用 Arena 切片
                    let reused = match (mr_slug, mr_span) {
                        (Some(mr), Some(span)) if mr.eq_ignore_ascii_case(cf) => Some(span),
                        _ => None,
                    };
                    if let Some((off, len)) = reused.or_else(|| push_arena_lower(&mut arena, cf)) {
                        by_curseforge_slug.push((off, len, entry_idx));
                    }
                }
            }
        } else {
            let Some(after) = skip_field(&raw, cursor, wire_type) else {
                break;
            };
            cursor = after;
        }
    }

    sort_and_dedup_index(&mut by_modrinth_slug, &arena);
    sort_and_dedup_index(&mut by_curseforge_slug, &arena);

    McModDatabase {
        arena: arena.into_boxed_str(),
        entries: entries.into_boxed_slice(),
        by_modrinth_slug: by_modrinth_slug.into_boxed_slice(),
        by_curseforge_slug: by_curseforge_slug.into_boxed_slice(),
    }
}

fn decode_entry(bytes: &[u8]) -> Option<(u32, &str, Option<&str>, Option<&str>)> {
    let mut wiki_id: u32 = 0;
    let mut chinese_name: &str = "";
    let mut cf_slug: Option<&str> = None;
    let mut mr_slug: Option<&str> = None;

    let mut cursor = 0usize;
    while cursor < bytes.len() {
        let (tag, next) = read_varint(bytes, cursor)?;
        cursor = next;
        let field_num = tag >> 3;
        let wire_type = (tag & 0x07) as u8;
        match (field_num, wire_type) {
            (1, 0) => {
                let (val, after) = read_varint(bytes, cursor)?;
                wiki_id = val as u32;
                cursor = after;
            }
            (2, 2) => {
                let (slice, after) = read_length_delimited(bytes, cursor)?;
                if let Ok(s) = std::str::from_utf8(slice) {
                    chinese_name = s;
                }
                cursor = after;
            }
            (3 | 4, 2) => {
                let (slice, after) = read_length_delimited(bytes, cursor)?;
                if let Some(trimmed) = std::str::from_utf8(slice)
                    .ok()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    if field_num == 3 {
                        cf_slug = Some(trimmed);
                    } else {
                        mr_slug = Some(trimmed);
                    }
                }
                cursor = after;
            }
            _ => {
                cursor = skip_field(bytes, cursor, wire_type)?;
            }
        }
    }

    if wiki_id == 0 {
        return None;
    }

    Some((wiki_id, chinese_name, cf_slug, mr_slug))
}

fn read_varint(bytes: &[u8], mut cursor: usize) -> Option<(u64, usize)> {
    let mut value = 0u64;
    let mut shift = 0u32;
    while cursor < bytes.len() && shift < 64 {
        let b = bytes[cursor];
        cursor += 1;
        value |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Some((value, cursor));
        }
        shift += 7;
    }
    None
}

fn read_length_delimited(bytes: &[u8], cursor: usize) -> Option<(&[u8], usize)> {
    let (len, start) = read_varint(bytes, cursor)?;
    let len = usize::try_from(len).ok()?;
    let end = start.checked_add(len)?;
    let slice = bytes.get(start..end)?;
    Some((slice, end))
}

fn skip_field(bytes: &[u8], cursor: usize, wire_type: u8) -> Option<usize> {
    match wire_type {
        0 => read_varint(bytes, cursor).map(|(_, next)| next),
        1 => cursor.checked_add(8).filter(|&end| end <= bytes.len()),
        2 => read_length_delimited(bytes, cursor).map(|(_, next)| next),
        5 => cursor.checked_add(4).filter(|&end| end <= bytes.len()),
        _ => None,
    }
}
