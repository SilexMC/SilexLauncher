//! MC 百科（mcmod.cn）离线编号与中文译名映射索引。
//!
//! 内嵌 GZip 压缩的 protobuf 数据库（`assets/mcmod.buf`），按 `ModrinthSlug`（及回退
//! `CurseForgeSlug`）提供 O(1) 离线查表，命中后可直接跳转 `https://www.mcmod.cn/class/{id}.html`，
//! 未命中时自动回退至 `https://www.mcmod.cn/s?key=...&site=all&filter=0`。

use std::collections::HashMap;
use std::io::Read;
use std::sync::OnceLock;

use flate2::read::GzDecoder;

use crate::modrinth::ProjectType;

const EMBEDDED_MCMOD_BUF: &[u8] = include_bytes!("../assets/mcmod.buf");

/// 单条 MC 百科离线条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McModEntry {
    /// MC 百科数字编号（对应 `https://www.mcmod.cn/class/{wiki_id}.html`）。
    pub wiki_id: u32,
    /// 中文译名（若无译名则为空字符串）。
    pub chinese_name: String,
}

struct McModDatabase {
    entries: Vec<McModEntry>,
    by_modrinth_slug: HashMap<String, usize>,
    by_curseforge_slug: HashMap<String, usize>,
}

static MCMOD_DB: OnceLock<McModDatabase> = OnceLock::new();

fn database() -> &'static McModDatabase {
    MCMOD_DB.get_or_init(|| load_database(EMBEDDED_MCMOD_BUF))
}

/// 按 Modrinth slug 查询对应的 MC 百科条目（大小写不敏感，未命中时回退匹配 CurseForge slug）。
pub fn lookup_by_slug(slug: &str) -> Option<&'static McModEntry> {
    let key = slug.trim().to_ascii_lowercase();
    if key.is_empty() {
        return None;
    }
    let db = database();
    let idx = db
        .by_modrinth_slug
        .get(&key)
        .or_else(|| db.by_curseforge_slug.get(&key))
        .copied()?;
    db.entries.get(idx)
}

/// 为社区项目生成 MC 百科直达链接（仅模组与数据包按 slug 匹配精确编号，其余或未命中回退站内搜索）。
pub fn project_wiki_url(project_type: ProjectType, slug: &str, title: &str) -> String {
    if matches!(project_type, ProjectType::Mod | ProjectType::DataPack)
        && let Some(entry) = lookup_by_slug(slug)
        && entry.wiki_id > 0
    {
        return format!("https://www.mcmod.cn/class/{}.html", entry.wiki_id);
    }
    build_search_url(title)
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

fn load_database(gz_bytes: &[u8]) -> McModDatabase {
    let mut raw = Vec::new();
    let mut decoder = GzDecoder::new(gz_bytes);
    if decoder.read_to_end(&mut raw).is_err() {
        return McModDatabase {
            entries: Vec::new(),
            by_modrinth_slug: HashMap::new(),
            by_curseforge_slug: HashMap::new(),
        };
    }

    let mut entries = Vec::with_capacity(24_000);
    let mut by_modrinth_slug = HashMap::with_capacity(20_000);
    let mut by_curseforge_slug = HashMap::with_capacity(24_000);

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
            if let Some((entry, cf_slug, mr_slug)) = decode_entry(slice) {
                let idx = entries.len();
                entries.push(entry);
                if let Some(mr) = mr_slug
                    && !mr.is_empty()
                {
                    by_modrinth_slug
                        .entry(mr.to_ascii_lowercase())
                        .or_insert(idx);
                }
                if let Some(cf) = cf_slug
                    && !cf.is_empty()
                {
                    by_curseforge_slug
                        .entry(cf.to_ascii_lowercase())
                        .or_insert(idx);
                }
            }
        } else {
            let Some(after) = skip_field(&raw, cursor, wire_type) else {
                break;
            };
            cursor = after;
        }
    }

    McModDatabase {
        entries,
        by_modrinth_slug,
        by_curseforge_slug,
    }
}

fn decode_entry(bytes: &[u8]) -> Option<(McModEntry, Option<String>, Option<String>)> {
    let mut wiki_id: u32 = 0;
    let mut chinese_name = String::new();
    let mut cf_slug: Option<String> = None;
    let mut mr_slug: Option<String> = None;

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
                    chinese_name = s.to_owned();
                }
                cursor = after;
            }
            (3, 2) => {
                let (slice, after) = read_length_delimited(bytes, cursor)?;
                if let Ok(s) = std::str::from_utf8(slice) {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        cf_slug = Some(trimmed.to_owned());
                    }
                }
                cursor = after;
            }
            (4, 2) => {
                let (slice, after) = read_length_delimited(bytes, cursor)?;
                if let Ok(s) = std::str::from_utf8(slice) {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        mr_slug = Some(trimmed.to_owned());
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

    Some((
        McModEntry {
            wiki_id,
            chinese_name,
        },
        cf_slug,
        mr_slug,
    ))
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
mod tests {
    use super::*;

    #[test]
    fn decodes_embedded_database_and_resolves_known_modrinth_slugs() {
        let sodium = lookup_by_slug("sodium");
        assert!(sodium.is_some(), "expected sodium in offline mcmod index");
        let fabric_api = lookup_by_slug("fabric-api");
        assert!(
            fabric_api.is_some(),
            "expected fabric-api in offline mcmod index"
        );
        let url = project_wiki_url(ProjectType::Mod, "sodium", "Sodium");
        assert!(
            url.starts_with("https://www.mcmod.cn/class/") && url.ends_with(".html"),
            "unexpected wiki url: {url}"
        );
    }

    #[test]
    fn falls_back_to_mcmod_search_for_unknown_or_non_mod_projects() {
        let unknown = project_wiki_url(ProjectType::Mod, "nonexistent-slug-xyz-99999", "My Mod");
        assert_eq!(
            unknown,
            "https://www.mcmod.cn/s?key=My+Mod&site=all&filter=0"
        );
        let modpack = project_wiki_url(ProjectType::Modpack, "sodium", "Fabulously Optimized");
        assert_eq!(
            modpack,
            "https://www.mcmod.cn/s?key=Fabulously+Optimized&site=all&filter=0"
        );
    }
}
