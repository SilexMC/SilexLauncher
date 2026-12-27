//! MC 百科（mcmod.cn）离线编号与中文译名映射索引。
//!
//! 内嵌 GZip 压缩的 protobuf 数据库（`assets/mcmod.buf`），使用单一连续字符串 Arena 与
//! 排序紧凑索引表存储，通过二分查找按 `ModrinthSlug`（及回退 `CurseForgeSlug`）提供离线查表；
//! 命中后可直接跳转 `https://www.mcmod.cn/class/{id}.html`，
//! 未命中时自动回退至 `https://www.mcmod.cn/s?key=...&site=all&filter=0`。

use std::io::Read;
use std::sync::OnceLock;

use flate2::read::GzDecoder;

use crate::modrinth::ProjectType;

const EMBEDDED_MCMOD_BUF: &[u8] = include_bytes!("../../assets/mcmod.buf");

/// 单条 MC 百科离线条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McModEntry {
    /// MC 百科数字编号（对应 `https://www.mcmod.cn/class/{wiki_id}.html`）。
    pub wiki_id: u32,
    /// 中文译名（若无译名则为空字符串）。
    pub chinese_name: String,
}

/// Arena 中的紧凑条目元数据（12 字节，无堆分配）。
#[derive(Clone, Copy)]
struct CompactEntry {
    wiki_id: u32,
    name_offset: u32,
    name_len: u16,
}

/// 排序紧凑索引项：`(slug_offset, slug_len, entry_idx)`。
type SlugIndexEntry = (u32, u16, u32);

/// 紧凑型离线 MC 百科索引库（全库仅 4 次堆分配）。
struct McModDatabase {
    arena: Box<str>,
    entries: Box<[CompactEntry]>,
    by_modrinth_slug: Box<[SlugIndexEntry]>,
    by_curseforge_slug: Box<[SlugIndexEntry]>,
}

impl McModDatabase {
    fn empty() -> Self {
        Self {
            arena: String::new().into_boxed_str(),
            entries: Vec::new().into_boxed_slice(),
            by_modrinth_slug: Vec::new().into_boxed_slice(),
            by_curseforge_slug: Vec::new().into_boxed_slice(),
        }
    }

    fn slice(&self, offset: u32, len: u16) -> &str {
        let start = offset as usize;
        let end = start.saturating_add(usize::from(len));
        self.arena.get(start..end).unwrap_or("")
    }

    fn find_entry_index(&self, key_lower: &str) -> Option<usize> {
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

    fn entry_at(&self, idx: usize) -> Option<McModEntry> {
        let compact = self.entries.get(idx)?;
        Some(McModEntry {
            wiki_id: compact.wiki_id,
            chinese_name: self.slice(compact.name_offset, compact.name_len).to_owned(),
        })
    }

    fn wiki_id_at(&self, idx: usize) -> Option<u32> {
        self.entries.get(idx).map(|e| e.wiki_id)
    }
}

static MCMOD_DB: OnceLock<McModDatabase> = OnceLock::new();

fn database() -> &'static McModDatabase {
    MCMOD_DB.get_or_init(|| load_database(EMBEDDED_MCMOD_BUF))
}

/// 按 Modrinth slug 查询对应的 MC 百科条目（大小写不敏感，未命中时回退匹配 CurseForge slug）。
pub fn lookup_by_slug(slug: &str) -> Option<McModEntry> {
    let trimmed = slug.trim();
    if trimmed.is_empty() {
        return None;
    }
    let db = database();
    let idx = lookup_index_case_insensitive(db, trimmed)?;
    db.entry_at(idx)
}

/// 为社区项目生成 MC 百科直达链接（仅模组与数据包按 slug 匹配精确编号，其余或未命中回退站内搜索）。
pub fn project_wiki_url(project_type: ProjectType, slug: &str, title: &str) -> String {
    if matches!(project_type, ProjectType::Mod | ProjectType::DataPack) {
        let trimmed = slug.trim();
        if !trimmed.is_empty() {
            let db = database();
            if let Some(idx) = lookup_index_case_insensitive(db, trimmed)
                && let Some(wiki_id) = db.wiki_id_at(idx)
                && wiki_id > 0
            {
                return format!("https://www.mcmod.cn/class/{wiki_id}.html");
            }
        }
    }
    build_search_url(title)
}

/// 大小写不敏感查表：短 ASCII slug 直接在栈缓冲转小写，避免查询期堆分配。
fn lookup_index_case_insensitive(db: &McModDatabase, trimmed: &str) -> Option<usize> {
    if trimmed.len() <= 128 && trimmed.is_ascii() {
        let mut buf = [0u8; 128];
        for (dst, &src) in buf.iter_mut().zip(trimmed.as_bytes()) {
            *dst = src.to_ascii_lowercase();
        }
        if let Ok(key) = std::str::from_utf8(&buf[..trimmed.len()]) {
            return db.find_entry_index(key);
        }
    }
    let key = trimmed.to_ascii_lowercase();
    db.find_entry_index(&key)
}

/// 构造 MC 百科站内搜索页 URL。
pub fn build_search_url(query: &str) -> String {
    let mut encoded = String::with_capacity(query.len() * 2);
    for b in query.trim().bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            encoded.push(b as char);
        } else if b == b' ' {
            encoded.push('+');
        } else {
            encoded.push('%');
            encoded.push(hex_upper(b >> 4));
            encoded.push(hex_upper(b & 0x0f));
        }
    }
    format!("https://www.mcmod.cn/s?key={encoded}&site=all&filter=0")
}

const fn hex_upper(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        _ => (b'A' + (n - 10)) as char,
    }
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

/// 对紧凑索引表按 slug 字典序排序，并去重保留首次出现的 `entry_idx`。
fn sort_and_dedup_index(index: &mut Vec<SlugIndexEntry>, arena: &str) {
    index.sort_unstable_by(|a, b| {
        let sa = arena
            .get(a.0 as usize..(a.0 as usize).saturating_add(usize::from(a.1)))
            .unwrap_or("");
        let sb = arena
            .get(b.0 as usize..(b.0 as usize).saturating_add(usize::from(b.1)))
            .unwrap_or("");
        sa.cmp(sb).then_with(|| a.2.cmp(&b.2))
    });
    index.dedup_by(|later, earlier| {
        let sa = arena
            .get(earlier.0 as usize..(earlier.0 as usize).saturating_add(usize::from(earlier.1)))
            .unwrap_or("");
        let sb = arena
            .get(later.0 as usize..(later.0 as usize).saturating_add(usize::from(later.1)))
            .unwrap_or("");
        sa == sb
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
                let (name_offset, name_len) = if chinese_name.is_empty() {
                    (0, 0)
                } else {
                    push_arena_str(&mut arena, chinese_name).unwrap_or((0, 0))
                };
                entries.push(CompactEntry {
                    wiki_id,
                    name_offset,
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
            (3, 2) => {
                let (slice, after) = read_length_delimited(bytes, cursor)?;
                if let Ok(s) = std::str::from_utf8(slice) {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        cf_slug = Some(trimmed);
                    }
                }
                cursor = after;
            }
            (4, 2) => {
                let (slice, after) = read_length_delimited(bytes, cursor)?;
                if let Ok(s) = std::str::from_utf8(slice) {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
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

#[cfg(test)]
#[path = "../../tests/mcmod/unit.rs"]
mod tests;
