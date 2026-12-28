//! 四大 Mod Loader 选型、互斥/共存规则与版本列表缓存状态。

pub(crate) mod actions;
pub(crate) mod drawer;
mod exec;
pub(crate) mod picker;

use silex_core::instance::LoaderKind;
use silex_core::loader::LoaderVersionSummary;
use silex_core::minecraft::InstallEvent;
use silex_core::net::DownloadProgressEvent;

use crate::features::downloads::DownloadTaskStage;

/// 可在安装配置页展示的四大 Mod Loader 固定顺序。
pub(crate) const CONFIGURABLE_LOADERS: &[LoaderKind] = &[
    LoaderKind::Forge,
    LoaderKind::NeoForge,
    LoaderKind::Fabric,
    LoaderKind::OptiFine,
];

/// 返回 Loader 的展示名称。
pub(crate) const fn loader_display_name(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Vanilla => "Vanilla",
        LoaderKind::Forge => "Forge",
        LoaderKind::NeoForge => "NeoForge",
        LoaderKind::Fabric => "Fabric",
        LoaderKind::OptiFine => "OptiFine",
    }
}

/// Loader 兼容性提示。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoaderCompatNote {
    /// 与已选 Fabric 互斥（选中后将自动清除 Fabric）。
    IncompatibleWithFabric,
    /// 与已选 NeoForge 互斥（选中后将自动清除 NeoForge）。
    IncompatibleWithNeoForge,
    /// 与已选 OptiFine 互斥（选中后将自动清除 OptiFine）。
    IncompatibleWithOptiFine,
    /// 可与已选 Forge 共存（将作为模组自动纳管并硬链接至实例 `mods/`）。
    CoexistsWithForge,
}

/// 单个 `(mc_version, loader_kind)` 版本列表缓存槽位。
#[derive(Debug, Clone, Default)]
pub(crate) enum LoaderListSlot {
    /// 尚未请求。
    #[default]
    Idle,
    /// 正在从远程拉取。
    Loading,
    /// 拉取成功并缓存结果。
    Loaded(Vec<LoaderVersionSummary>),
    /// 拉取失败并保留诊断摘要。
    Error(String),
}

/// 安装配置页当前的 Mod Loader 组合选择（支持 Forge + OptiFine 共存）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LoaderInstallSelection {
    /// 主加载器（仅限 `Fabric` / `NeoForge` / `Forge`）。
    pub(crate) primary: Option<(LoaderKind, String)>,
    /// 可选 OptiFine 版本（`<type>_<patch>`，如 `HD_U_I7`）。
    pub(crate) optifine: Option<String>,
}

impl LoaderInstallSelection {
    /// 选择某个 Loader 版本并自动执行互斥/共存规则。
    ///
    /// - 选 `Fabric` / `NeoForge`：替换主加载器并清空 OptiFine；
    /// - 选 `Forge`：替换主加载器并保留 OptiFine（共存）；
    /// - 选 `OptiFine`：设置 OptiFine；若主加载器为 Fabric/NeoForge 则清空，若为 Forge 则保留。
    pub(crate) fn select_loader(&mut self, kind: LoaderKind, version: String) {
        match kind {
            LoaderKind::Vanilla => {
                self.primary = None;
                self.optifine = None;
            }
            LoaderKind::Fabric | LoaderKind::NeoForge => {
                self.primary = Some((kind, version));
                self.optifine = None;
            }
            LoaderKind::Forge => {
                self.primary = Some((LoaderKind::Forge, version));
            }
            LoaderKind::OptiFine => {
                if let Some((primary_kind, _)) = self.primary
                    && primary_kind != LoaderKind::Forge
                {
                    self.primary = None;
                }
                self.optifine = Some(version);
            }
        }
    }

    /// 清除指定类型的 Loader 选择。
    pub(crate) fn clear_loader(&mut self, kind: LoaderKind) {
        match kind {
            LoaderKind::Vanilla => {
                self.primary = None;
                self.optifine = None;
            }
            LoaderKind::OptiFine => {
                self.optifine = None;
            }
            other => {
                if self.primary.as_ref().is_some_and(|(k, _)| *k == other) {
                    self.primary = None;
                }
            }
        }
    }

    /// 返回指定类型当前选中的版本号。
    pub(crate) fn selected_version(&self, kind: LoaderKind) -> Option<&str> {
        match kind {
            LoaderKind::OptiFine => self.optifine.as_deref(),
            other => self
                .primary
                .as_ref()
                .filter(|(k, _)| *k == other)
                .map(|(_, v)| v.as_str()),
        }
    }

    /// 返回针对某一行 Loader 的兼容性提示（仅在该行未选中且与当前组合产生关系时返回）。
    pub(crate) fn compat_note(&self, kind: LoaderKind) -> Option<LoaderCompatNote> {
        if self.selected_version(kind).is_some() {
            return None;
        }
        match kind {
            LoaderKind::OptiFine => match self.primary.as_ref().map(|(k, _)| *k) {
                Some(LoaderKind::Forge) => Some(LoaderCompatNote::CoexistsWithForge),
                Some(LoaderKind::Fabric) => Some(LoaderCompatNote::IncompatibleWithFabric),
                Some(LoaderKind::NeoForge) => Some(LoaderCompatNote::IncompatibleWithNeoForge),
                _ => None,
            },
            LoaderKind::Fabric | LoaderKind::NeoForge => {
                if self.optifine.is_some() {
                    Some(LoaderCompatNote::IncompatibleWithOptiFine)
                } else {
                    None
                }
            }
            LoaderKind::Forge => {
                if self.optifine.is_some() {
                    Some(LoaderCompatNote::CoexistsWithForge)
                } else {
                    None
                }
            }
            LoaderKind::Vanilla => None,
        }
    }

    /// 生成可读的已选组合摘要（如 `"Forge 47.3.0 + OptiFine HD_U_I7"`）；纯原版返回 `None`。
    pub(crate) fn summary_label(&self) -> Option<String> {
        match (&self.primary, &self.optifine) {
            (Some((kind, ver)), Some(of)) => Some(format!(
                "{} {ver} + OptiFine {of}",
                loader_display_name(*kind)
            )),
            (Some((kind, ver)), None) => Some(format!("{} {ver}", loader_display_name(*kind))),
            (None, Some(of)) => Some(format!("OptiFine {of}")),
            (None, None) => None,
        }
    }
}

/// 联合安装（原版 + Loader + Processor + OptiFine）经 60 ms 节流通道聚合的事件。
#[derive(Debug, Clone)]
pub(crate) enum InstallTaskEvent {
    /// 原版安装阶段事件透传。
    Vanilla(InstallEvent),
    /// 切换安装阶段及可选次级详情文案（如 `"Fabric 0.16.10"`）。
    Stage(DownloadTaskStage, Option<String>),
    /// 当前阶段计划文件总数。
    FilesTotal(usize),
    /// 当前阶段计划总字节数（用于按字节平滑计算百分比）。
    BytesTotal(u64),
    /// 当前在途文件的已下载字节数。
    InFlightBytes(u64),
    /// 单文件下载进度透传。
    DownloadProgress(DownloadProgressEvent),
    /// 全部阶段安装完成。
    Completed,
}
