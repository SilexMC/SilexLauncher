//! MC 百科（mcmod.cn）离线编号与中文译名映射索引。
//!
//! 内嵌 GZip 压缩的 protobuf 数据库（`assets/mcmod.buf`），使用单一连续字符串 Arena 与
//! 排序紧凑索引表存储，通过二分查找按 `ModrinthSlug`（及回退 `CurseForgeSlug`）提供离线查表；
//! 命中后可直接跳转 `https://www.mcmod.cn/class/{id}.html`，
//! 未命中时自动回退至 `https://www.mcmod.cn/s?key=...&site=all&filter=0`。

mod wire;

use std::sync::OnceLock;

use crate::modrinth::ProjectType;
use wire::{McModDatabase, load_embedded_database};

/// 单条 MC 百科离线条目。
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct McModEntry {
    /// MC 百科数字编号（对应 `https://www.mcmod.cn/class/{wiki_id}.html`）。
    pub(crate) wiki_id: u32,
    /// 中文译名（若无译名则为空字符串）。
    pub(crate) chinese_name: String,
}

static MCMOD_DB: OnceLock<McModDatabase> = OnceLock::new();

fn database() -> &'static McModDatabase {
    MCMOD_DB.get_or_init(load_embedded_database)
}

/// 返回离线数据库常驻内存占用估算字节数，供单元测试校验紧凑度。
#[cfg(test)]
pub(crate) fn database_footprint_bytes() -> usize {
    database().footprint_bytes()
}

/// 按 Modrinth slug 查询对应的 MC 百科条目（大小写不敏感，未命中时回退匹配 CurseForge slug）。
#[cfg(test)]
pub(crate) fn lookup_by_slug(slug: &str) -> Option<McModEntry> {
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
pub(crate) fn build_search_url(query: &str) -> String {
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

#[cfg(test)]
#[path = "../tests/unit/mcmod.rs"]
mod tests;
