//! Modrinth 社区资源分页摘要与计数、字节大小展示格式化纯函数。

/// 搜索结果分页摘要信息。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PaginationInfo {
    /// 当前页起始条目序号（1-indexed，空结果时为 0）。
    pub(crate) start: u32,
    /// 当前页结束条目序号（1-indexed，空结果时为 0）。
    pub(crate) end: u32,
    /// 总命中条目数。
    pub(crate) total: u32,
    /// 当前页码（1-indexed）。
    pub(crate) page: u32,
    /// 总页数（至少为 1）。
    pub(crate) total_pages: u32,
    /// 是否存在上一页。
    pub(crate) has_prev: bool,
    /// 是否存在下一页。
    pub(crate) has_next: bool,
}

/// 计算分页区间与上下页可用状态。
pub(crate) fn compute_pagination(
    offset: u32,
    limit: u32,
    total_hits: u32,
    current_len: usize,
) -> PaginationInfo {
    let safe_limit = limit.max(1);
    let total_pages = if total_hits == 0 {
        1
    } else {
        total_hits.div_ceil(safe_limit)
    };
    let page = (offset / safe_limit).saturating_add(1).min(total_pages);

    if total_hits == 0 || current_len == 0 {
        return PaginationInfo {
            start: 0,
            end: 0,
            total: total_hits,
            page,
            total_pages,
            has_prev: offset > 0,
            has_next: false,
        };
    }

    let len_u32 = u32::try_from(current_len).unwrap_or(u32::MAX);
    let start = offset.saturating_add(1);
    let end = offset.saturating_add(len_u32).min(total_hits);
    PaginationInfo {
        start,
        end,
        total: total_hits,
        page,
        total_pages,
        has_prev: offset > 0,
        has_next: offset.saturating_add(len_u32) < total_hits,
    }
}

/// 将下载量/关注数格式化为紧凑计数（如 `1.2K` / `3.4M`）。
pub(crate) fn format_compact_count(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}K", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}

/// 将字节大小格式化为可读文本（`B` / `KB` / `MB` / `GB`）。
pub(crate) fn format_file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;

    let size = bytes as f64;
    if size >= GB {
        format!("{:.2} GB", size / GB)
    } else if size >= MB {
        format!("{:.1} MB", size / MB)
    } else if size >= KB {
        format!("{:.0} KB", size / KB)
    } else {
        format!("{bytes} B")
    }
}

/// 将可能包含换行符或连续空白的文本折叠为单行摘要，避免破坏固定行高列表排版。
pub(crate) fn collapse_single_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}
