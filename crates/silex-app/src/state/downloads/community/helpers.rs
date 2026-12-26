//! Modrinth 社区资源检索筛选、版本分组、分页与展示格式化纯函数。

use std::collections::{HashMap, HashSet};

use silex_content::modrinth::{DependencyType, InstallTarget, ProjectType, ProjectVersion};
use silex_content::store::ResourceKind;
use silex_core::instance::LoaderKind;
use silex_core::minecraft::{VersionManifest, VersionType};

use super::facets::CURATED_MC_VERSIONS;
#[allow(unused_imports)]
pub(crate) use super::facets::{FilterOption, category_options_for, loader_options_for};

/// 按主 Minecraft 版本（模组/整合包附带加载器）聚合后的项目版本分组。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VersionMcGroup {
    /// 稳定分组唯一键（用于展开态与动效标识，如 `26.4.1::neoforge` 或 `26.4.1`）。
    pub(crate) key: String,
    /// 主 Minecraft 版本号（空字符串表示未标注游戏版本）。
    pub(crate) mc_version: String,
    /// 展示用加载器名称（仅模组与整合包填充，如 `NeoForge` / `Fabric`）。
    pub(crate) loader_label: Option<String>,
    /// 是否精确匹配当前目标实例的游戏版本与加载器（用于置顶推荐展示）。
    pub(crate) recommended: bool,
    /// 该分组内去重后的必要前置项目 ID 列表。
    pub(crate) required_dep_ids: Vec<String>,
    /// 该分组内去重后的可选前置项目 ID 列表。
    pub(crate) optional_dep_ids: Vec<String>,
    /// 该分组下按原始顺序保留的项目版本列表。
    pub(crate) versions: Vec<ProjectVersion>,
}

/// 将实例 [`LoaderKind`] 转换为 Modrinth 标准加载器标识（原版与独立 OptiFine 返回 `None`）。
pub(crate) const fn instance_loader_slug(kind: LoaderKind) -> Option<&'static str> {
    match kind {
        LoaderKind::Fabric => Some("fabric"),
        LoaderKind::NeoForge => Some("neoforge"),
        LoaderKind::Forge => Some("forge"),
        LoaderKind::Vanilla | LoaderKind::OptiFine => None,
    }
}

/// 标记与目标实例（MC 版本 + 加载器）精确匹配的版本分组并将其稳定置顶。
pub(crate) fn prioritize_groups_for_target(
    groups: &mut [VersionMcGroup],
    project_type: ProjectType,
    target_mc: Option<&str>,
    target_loader: Option<&str>,
) {
    let Some(mc) = target_mc.map(str::trim).filter(|s| !s.is_empty()) else {
        for g in groups.iter_mut() {
            g.recommended = false;
        }
        return;
    };
    let require_loader = matches!(project_type, ProjectType::Mod | ProjectType::Modpack);
    let loader_norm = target_loader
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);

    for g in groups.iter_mut() {
        let any_mc = g.mc_version.eq_ignore_ascii_case(mc)
            || g.versions
                .iter()
                .any(|v| v.game_versions.iter().any(|gv| gv.eq_ignore_ascii_case(mc)));
        let loader_match = if require_loader {
            match &loader_norm {
                Some(want) => g
                    .loader_label
                    .as_deref()
                    .is_some_and(|l| l.eq_ignore_ascii_case(want)),
                None => true,
            }
        } else {
            true
        };
        g.recommended = any_mc && loader_match;
    }

    groups.sort_by_key(|g| {
        let exact_mc = g.mc_version.eq_ignore_ascii_case(mc);
        let any_mc = exact_mc
            || g.versions
                .iter()
                .any(|v| v.game_versions.iter().any(|gv| gv.eq_ignore_ascii_case(mc)));
        match (g.recommended, any_mc, exact_mc) {
            (true, _, true) => 0u8,
            (true, _, false) => 1u8,
            (false, true, true) => 2u8,
            (false, true, false) => 3u8,
            _ => 4u8,
        }
    });
}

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

/// 合并原版清单最新正式版与常用版本，生成去重且有序的 MC 版本筛选列表。
pub(crate) fn available_mc_versions(manifest: Option<&VersionManifest>) -> Vec<String> {
    let mut out = Vec::with_capacity(28);
    let mut seen = HashSet::new();
    if let Some(m) = manifest {
        for entry in m
            .versions
            .iter()
            .filter(|v| v.version_type == VersionType::Release)
            .take(20)
        {
            if seen.insert(entry.id.clone()) {
                out.push(entry.id.clone());
            }
        }
    }
    for &ver in CURATED_MC_VERSIONS {
        if seen.insert(ver.to_owned()) {
            out.push(ver.to_owned());
        }
    }
    out
}

/// 判断版本字符串是否为标准正式版（由 2~3 段纯数字以 `.` 连接，如 `26.4.1`、`1.21.4`、`1.14`）。
pub(crate) fn is_release_mc_version(ver: &str) -> bool {
    let trimmed = ver.trim();
    if trimmed.is_empty() {
        return false;
    }
    let mut count = 0usize;
    for part in trimmed.split('.') {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        count += 1;
    }
    (2..=3).contains(&count)
}

/// 提取正式版的主版本系列（前两段 `major.minor`，如 `1.20.4` → `1.20`、`26.4.1` → `26.4`）。
pub(crate) fn mc_version_major_series(ver: &str) -> Option<String> {
    if !is_release_mc_version(ver) {
        return None;
    }
    let mut parts = ver.trim().split('.');
    let major = parts.next()?;
    let minor = parts.next()?;
    Some(format!("{major}.{minor}"))
}

#[derive(Debug, PartialEq, Eq)]
enum VersionToken<'a> {
    Num(u64),
    Text(&'a str),
}

fn tokenize_version(s: &str) -> Vec<VersionToken<'_>> {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if let Ok(n) = s[start..i].parse::<u64>() {
                out.push(VersionToken::Num(n));
            }
        } else if bytes[i] == b'.' || bytes[i] == b'-' || bytes[i] == b'_' {
            i += 1;
        } else {
            let start = i;
            while i < bytes.len()
                && !bytes[i].is_ascii_digit()
                && bytes[i] != b'.'
                && bytes[i] != b'-'
                && bytes[i] != b'_'
            {
                i += 1;
            }
            out.push(VersionToken::Text(&s[start..i]));
        }
    }
    out
}

/// 自然数值感知的 MC 版本降序比较（确保 `26.4.1 > 26.4 > 1.21.4 > 1.14` 且 `snapshot-10 > snapshot-8`）。
fn compare_mc_version_desc(a: &str, b: &str) -> std::cmp::Ordering {
    let ta = tokenize_version(a);
    let tb = tokenize_version(b);
    for (x, y) in ta.iter().zip(tb.iter()) {
        let ord = match (x, y) {
            (VersionToken::Num(nx), VersionToken::Num(ny)) => ny.cmp(nx),
            (VersionToken::Text(sx), VersionToken::Text(sy)) => sy.cmp(sx),
            (VersionToken::Num(_), VersionToken::Text(_)) => std::cmp::Ordering::Less,
            (VersionToken::Text(_), VersionToken::Num(_)) => std::cmp::Ordering::Greater,
        };
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    tb.len().cmp(&ta.len())
}

/// 从已排序的版本分组中提取快速筛选栏所需的正式版大版本系列及是否存在快照版。
pub(crate) fn collect_detail_version_filters(groups: &[VersionMcGroup]) -> (Vec<String>, bool) {
    let mut series = Vec::new();
    let mut seen = HashSet::new();
    let mut has_snapshots = false;

    for g in groups {
        if g.mc_version.is_empty() {
            continue;
        }
        if let Some(major) = mc_version_major_series(&g.mc_version) {
            if seen.insert(major.clone()) {
                series.push(major);
            }
        } else {
            has_snapshots = true;
        }
    }

    (series, has_snapshots)
}

fn format_loader_display(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "fabric" => "Fabric".to_owned(),
        "neoforge" => "NeoForge".to_owned(),
        "forge" => "Forge".to_owned(),
        "quilt" => "Quilt".to_owned(),
        "liteloader" => "LiteLoader".to_owned(),
        "rift" => "Rift".to_owned(),
        other if !other.is_empty() => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        }
        _ => String::new(),
    }
}

/// 按游戏版本（模组与整合包额外按加载器拆分）进行分组：正式版置顶降序排列，快照/预览版排在最低正式版下方降序排列。
pub(crate) fn group_versions_by_mc(
    versions: &[ProjectVersion],
    project_type: ProjectType,
) -> Vec<VersionMcGroup> {
    let split_by_loader = matches!(project_type, ProjectType::Mod | ProjectType::Modpack);
    let mut groups: Vec<VersionMcGroup> = Vec::new();
    let mut index_by_key: HashMap<String, usize> = HashMap::new();

    for ver in versions {
        let mc = ver
            .game_versions
            .first()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or("")
            .to_owned();
        let loader_label = if split_by_loader {
            ver.loaders
                .first()
                .map(|l| format_loader_display(l))
                .filter(|l| !l.is_empty())
        } else {
            None
        };
        let key = match &loader_label {
            Some(loader) => format!("{mc}::{}", loader.to_ascii_lowercase()),
            None => mc.clone(),
        };

        let idx = if let Some(&idx) = index_by_key.get(&key) {
            idx
        } else {
            let idx = groups.len();
            index_by_key.insert(key.clone(), idx);
            groups.push(VersionMcGroup {
                key,
                mc_version: mc,
                loader_label,
                recommended: false,
                required_dep_ids: Vec::new(),
                optional_dep_ids: Vec::new(),
                versions: Vec::new(),
            });
            idx
        };

        let grp = &mut groups[idx];
        for dep in &ver.dependencies {
            let Some(pid) = dep
                .project_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            match dep.dependency_type {
                DependencyType::Required => {
                    if !grp.required_dep_ids.iter().any(|existing| existing == pid) {
                        grp.required_dep_ids.push(pid.to_owned());
                    }
                }
                DependencyType::Optional => {
                    if !grp.optional_dep_ids.iter().any(|existing| existing == pid) {
                        grp.optional_dep_ids.push(pid.to_owned());
                    }
                }
                _ => {}
            }
        }
        grp.versions.push(ver.clone());
    }

    groups.sort_by(|a, b| {
        let rank = |ver: &str| -> u8 {
            if is_release_mc_version(ver) {
                0
            } else if !ver.is_empty() {
                1
            } else {
                2
            }
        };
        rank(&a.mc_version)
            .cmp(&rank(&b.mc_version))
            .then_with(|| compare_mc_version_desc(&a.mc_version, &b.mc_version))
            .then_with(|| a.loader_label.cmp(&b.loader_label))
    });

    groups
}

/// 统计指定版本中 `required` 级别前置依赖的数量。
pub(crate) fn required_dependency_count(version: &ProjectVersion) -> usize {
    version
        .dependencies
        .iter()
        .filter(|dep| dep.dependency_type == DependencyType::Required)
        .count()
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

/// 根据项目类型与选定实例/存档构造 [`InstallTarget`]。
pub(crate) fn build_install_target(
    project_type: ProjectType,
    instance_id: &str,
    world_folder: Option<&str>,
) -> Option<InstallTarget> {
    let inst = instance_id.trim();
    if inst.is_empty() {
        return None;
    }
    match project_type {
        ProjectType::Mod => Some(InstallTarget::InstanceDir {
            instance_id: inst.to_owned(),
            kind: ResourceKind::Mod,
        }),
        ProjectType::ResourcePack => Some(InstallTarget::InstanceDir {
            instance_id: inst.to_owned(),
            kind: ResourceKind::ResourcePack,
        }),
        ProjectType::Shader => Some(InstallTarget::InstanceDir {
            instance_id: inst.to_owned(),
            kind: ResourceKind::ShaderPack,
        }),
        ProjectType::DataPack => {
            let world = world_folder.map(str::trim).filter(|w| !w.is_empty())?;
            Some(InstallTarget::WorldDataPack {
                instance_id: inst.to_owned(),
                world_folder: world.to_owned(),
            })
        }
        ProjectType::Modpack | ProjectType::Unknown => None,
    }
}
