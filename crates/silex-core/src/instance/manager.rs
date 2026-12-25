//! 方案 A 独立实例管理器（`instances/<id>/` 完整生命周期 CRUD）。

use std::cmp::Ordering;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use uuid::Uuid;

use crate::error::{CoreError, Result};
use crate::instance::manifest::{
    INSTANCE_MANIFEST_FILE_NAME, InstanceManifest, InstanceRecord, LoaderSpec,
    validate_single_segment,
};
use crate::instance::model::InstanceConfig;
use crate::instance::scanner::SkippedInstance;
use crate::platform::config::StorageLayout;

/// 实例初始化时自动创建的标准隔离目录名列表。
const INSTANCE_SUBDIRS: &[&str] = &[
    "mods",
    "resourcepacks",
    "shaderpacks",
    "saves",
    "config",
    "logs",
];

/// 创建独立实例的请求参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateInstanceRequest {
    /// 用户可见显示名称（允许与其他实例重名）。
    pub name: String,
    /// 目标 Minecraft 原版版本号（例如 `1.21.4`）。
    pub mc_version: String,
    /// Mod Loader 规格（默认为原版）。
    pub loader: LoaderSpec,
    /// 可选自定义图标路径。
    pub icon_path: Option<PathBuf>,
    /// 可选初始单实例覆写配置。
    pub overrides: InstanceConfig,
    /// 可选显式指定稳定目录 ID；未指定时自动生成无冲突 slug。
    pub custom_id: Option<String>,
}

impl CreateInstanceRequest {
    /// 使用显示名与原版版本号构造最简创建请求。
    pub fn new(name: impl Into<String>, mc_version: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            mc_version: mc_version.into(),
            loader: LoaderSpec::vanilla(),
            icon_path: None,
            overrides: InstanceConfig::default(),
            custom_id: None,
        }
    }

    /// 指定 Mod Loader 规格。
    pub fn with_loader(mut self, loader: LoaderSpec) -> Self {
        self.loader = loader;
        self
    }

    /// 指定自定义稳定 ID。
    pub fn with_custom_id(mut self, custom_id: impl Into<String>) -> Self {
        self.custom_id = Some(custom_id.into());
        self
    }
}

/// `instances/` 目录扫描结果报告。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ManagedInstancesReport {
    /// 成功加载的独立实例列表（按最后游玩时间降序、创建时间降序、ID 升序排列）。
    pub instances: Vec<InstanceRecord>,
    /// 缺失或损坏 `instance.toml` 而被跳过的目录列表。
    pub skipped: Vec<SkippedInstance>,
}

/// 方案 A 独立实例管理器。
#[derive(Debug, Clone)]
pub struct InstanceManager {
    layout: StorageLayout,
}

impl InstanceManager {
    /// 基于方案 A 存储布局构造实例管理器。
    pub fn new(layout: StorageLayout) -> Self {
        Self { layout }
    }

    /// 基于存储根目录构造实例管理器。
    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        Self::new(StorageLayout::new(root))
    }

    /// 返回当前绑定的存储路径布局。
    pub fn layout(&self) -> &StorageLayout {
        &self.layout
    }

    /// 创建一个新的独立实例，初始化隔离目录并原子写入 `instance.toml`。
    pub fn create(&self, req: CreateInstanceRequest) -> Result<InstanceRecord> {
        let trimmed_name = req.name.trim();
        if trimmed_name.is_empty() {
            return Err(CoreError::InvalidConfig {
                detail: "instance name must not be empty".to_owned(),
            });
        }
        validate_single_segment("mc_version", &req.mc_version)?;
        req.loader.validate()?;
        req.overrides.validate()?;

        let instances_dir = self.layout.instances_dir();
        fs::create_dir_all(&instances_dir).map_err(|source| io_err(&instances_dir, source))?;

        let id = match req.custom_id {
            Some(custom) => {
                validate_single_segment("custom_id", &custom)?;
                if self.layout.instance_dir(&custom).exists() {
                    return Err(CoreError::InvalidConfig {
                        detail: format!("instance id already exists: {custom}"),
                    });
                }
                custom
            }
            None => allocate_unique_id(&instances_dir, trimmed_name, &req.mc_version),
        };

        let instance_dir = self.layout.instance_dir(&id);
        fs::create_dir_all(&instance_dir).map_err(|source| io_err(&instance_dir, source))?;
        for sub in INSTANCE_SUBDIRS {
            let sub_path = instance_dir.join(sub);
            fs::create_dir_all(&sub_path).map_err(|source| io_err(&sub_path, source))?;
        }

        let manifest = InstanceManifest {
            id,
            name: trimmed_name.to_owned(),
            mc_version: req.mc_version,
            loader: req.loader,
            icon_path: req.icon_path,
            created_at: now_unix_secs(),
            last_played_at: None,
            play_time_secs: 0,
            overrides: req.overrides,
        };
        manifest.save_to_dir(&instance_dir)?;

        Ok(InstanceRecord {
            manifest,
            instance_dir,
        })
    }

    /// 扫描 `instances/` 目录下的全部实例；损坏或缺失清单的目录容错跳过。
    pub fn list(&self) -> Result<ManagedInstancesReport> {
        let instances_dir = self.layout.instances_dir();
        let entries = match fs::read_dir(&instances_dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == ErrorKind::NotFound => {
                return Ok(ManagedInstancesReport::default());
            }
            Err(source) => return Err(io_err(&instances_dir, source)),
        };

        let mut report = ManagedInstancesReport::default();

        for entry in entries {
            let entry = entry.map_err(|source| io_err(&instances_dir, source))?;
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }

            let dir_name = entry.file_name().to_string_lossy().into_owned();
            let manifest_path = path.join(INSTANCE_MANIFEST_FILE_NAME);
            if !manifest_path.is_file() {
                report.skipped.push(SkippedInstance {
                    dir_name,
                    path,
                    reason: format!("missing {INSTANCE_MANIFEST_FILE_NAME}"),
                });
                continue;
            }

            match InstanceManifest::load_from_dir(&path) {
                Ok(mut manifest) => {
                    if manifest.id != dir_name {
                        manifest.id = dir_name;
                    }
                    report.instances.push(InstanceRecord {
                        manifest,
                        instance_dir: path,
                    });
                }
                Err(err) => {
                    report.skipped.push(SkippedInstance {
                        dir_name,
                        path,
                        reason: err.to_string(),
                    });
                }
            }
        }

        report.instances.sort_by(|a, b| {
            match (a.manifest.last_played_at, b.manifest.last_played_at) {
                (Some(ta), Some(tb)) => tb.cmp(&ta),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            }
            .then_with(|| b.manifest.created_at.cmp(&a.manifest.created_at))
            .then_with(|| a.manifest.id.cmp(&b.manifest.id))
        });
        report.skipped.sort_by(|a, b| a.dir_name.cmp(&b.dir_name));

        Ok(report)
    }

    /// 按稳定 `id` 读取单个独立实例。
    pub fn get(&self, id: &str) -> Result<InstanceRecord> {
        validate_single_segment("instance_id", id)?;
        let instance_dir = self.layout.instance_dir(id);
        let manifest = InstanceManifest::load_from_dir(&instance_dir)?;
        Ok(InstanceRecord {
            manifest,
            instance_dir,
        })
    }

    /// 修改实例显示名称（不动目录名与 `id`），原子写回 `instance.toml`。
    pub fn rename(&self, id: &str, new_name: &str) -> Result<InstanceRecord> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return Err(CoreError::InvalidConfig {
                detail: "instance name must not be empty".to_owned(),
            });
        }
        let mut record = self.get(id)?;
        record.manifest.name = trimmed.to_owned();
        record.manifest.save_to_dir(&record.instance_dir)?;
        Ok(record)
    }

    /// 更新指定实例的单实例覆写配置并原子落盘。
    pub fn update_overrides(&self, id: &str, overrides: InstanceConfig) -> Result<InstanceRecord> {
        overrides.validate()?;
        let mut record = self.get(id)?;
        record.manifest.overrides = overrides;
        record.manifest.save_to_dir(&record.instance_dir)?;
        Ok(record)
    }

    /// 更新指定实例绑定的 Mod Loader 规格并原子落盘。
    pub fn update_loader(&self, id: &str, loader: LoaderSpec) -> Result<InstanceRecord> {
        loader.validate()?;
        let mut record = self.get(id)?;
        record.manifest.loader = loader;
        record.manifest.save_to_dir(&record.instance_dir)?;
        Ok(record)
    }

    /// 更新指定实例的自定义图标路径并原子落盘。
    pub fn update_icon(&self, id: &str, icon_path: Option<PathBuf>) -> Result<InstanceRecord> {
        let mut record = self.get(id)?;
        record.manifest.icon_path = icon_path;
        record.manifest.save_to_dir(&record.instance_dir)?;
        Ok(record)
    }

    /// 记录一次游戏游玩会话，更新 `last_played_at` 与累计 `play_time_secs`。
    pub fn record_play_session(
        &self,
        id: &str,
        played_secs: u64,
        ended_at: u64,
    ) -> Result<InstanceRecord> {
        let mut record = self.get(id)?;
        record.manifest.last_played_at = Some(ended_at);
        record.manifest.play_time_secs = record.manifest.play_time_secs.saturating_add(played_secs);
        record.manifest.save_to_dir(&record.instance_dir)?;
        Ok(record)
    }

    /// 删除指定稳定 `id` 对应的独立实例目录。
    pub fn remove(&self, id: &str) -> Result<()> {
        validate_single_segment("instance_id", id)?;
        let instance_dir = self.layout.instance_dir(id);
        if !instance_dir.is_dir() {
            return Err(io_err(
                &instance_dir,
                std::io::Error::new(ErrorKind::NotFound, "instance directory not found"),
            ));
        }
        fs::remove_dir_all(&instance_dir).map_err(|source| io_err(&instance_dir, source))
    }
}

/// 基于显示名或 MC 版本生成无碰撞的安全稳定目录 ID。
fn allocate_unique_id(instances_dir: &Path, name: &str, mc_version: &str) -> String {
    let base = slugify(name);
    let prefix = if base.is_empty() {
        let ver_slug = slugify(mc_version);
        if ver_slug.is_empty() {
            "instance".to_owned()
        } else {
            format!("mc-{ver_slug}")
        }
    } else {
        base
    };

    if !instances_dir.join(&prefix).exists() {
        return prefix;
    }

    for suffix in 2..=9999u32 {
        let candidate = format!("{prefix}-{suffix}");
        if !instances_dir.join(&candidate).exists() {
            return candidate;
        }
    }

    let short_uuid = Uuid::new_v4().simple().to_string();
    format!("{prefix}-{}", &short_uuid[..8])
}

/// 将任意显示名转换为跨平台安全的小写 ASCII slug。
fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if (ch == '-' || ch == '_' || ch == '.' || ch.is_whitespace())
            && !out.is_empty()
            && !prev_dash
        {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 48 {
            break;
        }
    }
    out.trim_matches('-').to_owned()
}

/// 返回当前 Unix Epoch 秒时间戳。
fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 包装路径相关的标准 I/O 错误。
fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}
