//! 方案 A 独立实例清单模型（`instances/<instance_id>/instance.toml`）。
//!
//! 每个独立实例以稳定目录名 `id` 存放在 `<silex_root>/instances/<id>/` 下，
//! 修改显示名称（`name`）仅更新 `instance.toml` 而无需重命名目录。

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{CoreError, Result};
use crate::instance::model::InstanceConfig;

/// 方案 A 独立实例清单文件名（存放于 `instances/<id>/instance.toml`）。
pub const INSTANCE_MANIFEST_FILE_NAME: &str = "instance.toml";

/// 实例所绑定的 Mod Loader 类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoaderKind {
    /// 纯原版 Minecraft（无 Mod Loader）。
    #[default]
    Vanilla,
    /// Fabric Loader。
    Fabric,
    /// NeoForge Loader。
    NeoForge,
    /// Minecraft Forge Loader。
    Forge,
    /// OptiFine（独立安装或配合 Forge）。
    OptiFine,
}

/// 实例 Mod Loader 规格描述。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LoaderSpec {
    /// Loader 类型（默认原版）。
    #[serde(default)]
    pub kind: LoaderKind,
    /// Loader 版本号（原版为 `None`）。
    #[serde(default)]
    pub version: Option<String>,
    /// 对应 `shared/versions/<version_id>/` 中的启动版本 ID（为空时回退至 `mc_version`）。
    #[serde(default)]
    pub version_id: Option<String>,
}

impl LoaderSpec {
    /// 构造原版 Loader 规格。
    pub fn vanilla() -> Self {
        Self::default()
    }

    /// 构造指定类型与版本的 Mod Loader 规格。
    pub fn new(kind: LoaderKind, version: impl Into<String>) -> Self {
        Self {
            kind,
            version: Some(version.into()),
            version_id: None,
        }
    }

    /// 附加关联的 `shared/versions/<version_id>` 标识。
    pub fn with_version_id(mut self, version_id: impl Into<String>) -> Self {
        self.version_id = Some(version_id.into());
        self
    }

    /// 校验 Loader 规格合法性。
    pub fn validate(&self) -> Result<()> {
        if self.kind != LoaderKind::Vanilla {
            let valid_ver = self
                .version
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty());
            if !valid_ver {
                return Err(CoreError::InvalidConfig {
                    detail: format!("loader {:?} requires a non-empty version", self.kind),
                });
            }
        }
        if let Some(vid) = &self.version_id {
            validate_single_segment("loader.version_id", vid)?;
        }
        Ok(())
    }
}

/// 方案 A 独立实例持久化清单（序列化为 `instance.toml`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceManifest {
    /// 实例稳定唯一 ID（与目录名一致，改显示名不变）。
    pub id: String,
    /// 用户可见显示名称（允许不同实例重名）。
    pub name: String,
    /// 目标 Minecraft 原版版本号（例如 `1.21.4`）。
    pub mc_version: String,
    /// 绑定的 Mod Loader 规格。
    #[serde(default)]
    pub loader: LoaderSpec,
    /// 自定义图标路径（可选）。
    #[serde(default)]
    pub icon_path: Option<PathBuf>,
    /// 实例创建时间戳（Unix Epoch 秒）。
    #[serde(default)]
    pub created_at: u64,
    /// 最后一次游玩结束时间戳（Unix Epoch 秒，未游玩过为 `None`）。
    #[serde(default)]
    pub last_played_at: Option<u64>,
    /// 累计游玩时长（秒）。
    #[serde(default)]
    pub play_time_secs: u64,
    /// 单实例覆写配置（Java、内存、窗口尺寸与自定义 JVM 参数）。
    #[serde(default)]
    pub overrides: InstanceConfig,
}

impl InstanceManifest {
    /// 返回启动时应加载的 `shared/versions/` 目标版本 ID。
    pub fn launch_version_id(&self) -> &str {
        self.loader
            .version_id
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or(&self.mc_version)
    }

    /// 校验清单字段与单实例覆写配置的合法性。
    pub fn validate(&self) -> Result<()> {
        validate_single_segment("instance.id", &self.id)?;
        if self.name.trim().is_empty() {
            return Err(CoreError::InvalidConfig {
                detail: "instance name must not be empty".to_owned(),
            });
        }
        validate_single_segment("instance.mc_version", &self.mc_version)?;
        self.loader.validate()?;
        self.overrides.validate()?;
        Ok(())
    }

    /// 将实例清单序列化为可读 TOML 文本。
    pub fn to_toml_string(&self) -> Result<String> {
        toml::to_string_pretty(self).map_err(|err| CoreError::InvalidConfig {
            detail: format!("failed to serialize instance manifest to toml: {err}"),
        })
    }

    /// 从 TOML 文本反序列化并校验实例清单。
    pub fn from_toml_str(raw: &str) -> Result<Self> {
        let manifest: Self = toml::from_str(raw).map_err(|err| CoreError::InvalidConfig {
            detail: format!("failed to parse instance manifest toml: {err}"),
        })?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// 从实例目录加载并校验 `instance.toml`。
    pub fn load_from_dir(instance_dir: &Path) -> Result<Self> {
        let manifest_path = instance_dir.join(INSTANCE_MANIFEST_FILE_NAME);
        let raw = match fs::read_to_string(&manifest_path) {
            Ok(content) => content,
            Err(err) if err.kind() == ErrorKind::InvalidData => {
                return Err(CoreError::InvalidConfig {
                    detail: format!("instance manifest is not valid utf-8: {err}"),
                });
            }
            Err(source) => return Err(io_err(&manifest_path, source)),
        };
        Self::from_toml_str(&raw)
    }

    /// 校验并以“临时文件 + `sync_all` + 原子重命名”方式保存 `instance.toml`。
    pub fn save_to_dir(&self, instance_dir: &Path) -> Result<PathBuf> {
        self.validate()?;
        let content = self.to_toml_string()?;

        fs::create_dir_all(instance_dir).map_err(|source| io_err(instance_dir, source))?;

        let target_path = instance_dir.join(INSTANCE_MANIFEST_FILE_NAME);
        let tmp_name = format!(".{INSTANCE_MANIFEST_FILE_NAME}.{}.tmp", Uuid::new_v4());
        let tmp_path = instance_dir.join(tmp_name);

        let write_result = (|| -> std::io::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp_path)?;
            file.write_all(content.as_bytes())?;
            file.sync_all()?;
            Ok(())
        })();

        if let Err(source) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(io_err(&tmp_path, source));
        }

        if let Err(source) = fs::rename(&tmp_path, &target_path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(io_err(&target_path, source));
        }

        Ok(target_path)
    }
}

/// 方案 A 独立实例运行态记录（清单 + 实例根目录路径视图）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceRecord {
    /// 持久化实例清单。
    pub manifest: InstanceManifest,
    /// 实例独立根目录（`<silex_root>/instances/<id>`，同时作为 `--gameDir`）。
    pub instance_dir: PathBuf,
}

impl InstanceRecord {
    /// 返回实例 `instance.toml` 完整路径。
    pub fn manifest_path(&self) -> PathBuf {
        self.instance_dir.join(INSTANCE_MANIFEST_FILE_NAME)
    }

    /// 返回实例 `mods/` 目录路径。
    pub fn mods_dir(&self) -> PathBuf {
        self.instance_dir.join("mods")
    }

    /// 返回实例 `resourcepacks/` 目录路径。
    pub fn resourcepacks_dir(&self) -> PathBuf {
        self.instance_dir.join("resourcepacks")
    }

    /// 返回实例 `shaderpacks/` 目录路径。
    pub fn shaderpacks_dir(&self) -> PathBuf {
        self.instance_dir.join("shaderpacks")
    }

    /// 返回实例独占 `saves/` 目录路径。
    pub fn saves_dir(&self) -> PathBuf {
        self.instance_dir.join("saves")
    }

    /// 返回实例独占 `config/` 目录路径。
    pub fn config_dir(&self) -> PathBuf {
        self.instance_dir.join("config")
    }

    /// 返回实例独占 `logs/` 目录路径。
    pub fn logs_dir(&self) -> PathBuf {
        self.instance_dir.join("logs")
    }

    /// 返回实例启动解压使用的 `natives/` 目录路径。
    pub fn natives_dir(&self) -> PathBuf {
        self.instance_dir.join("natives")
    }
}

/// 校验字段值为单个安全的路径片段，杜绝路径穿越。
pub(crate) fn validate_single_segment(field: &str, value: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(CoreError::InvalidConfig {
            detail: format!("{field} must not be empty"),
        });
    }
    if value.contains('/') || value.contains('\\') || value.contains('\0') {
        return Err(CoreError::InvalidConfig {
            detail: format!("{field} contains invalid path characters: {value}"),
        });
    }
    let mut comps = Path::new(value).components();
    let is_single_normal = matches!(
        (comps.next(), comps.next()),
        (Some(Component::Normal(_)), None)
    );
    if !is_single_normal {
        return Err(CoreError::InvalidConfig {
            detail: format!("{field} must be a single normal path segment: {value}"),
        });
    }
    Ok(())
}

/// 包装路径相关的标准 I/O 错误。
fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}
