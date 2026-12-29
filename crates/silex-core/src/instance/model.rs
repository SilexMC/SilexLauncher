//! 本地已安装版本/实例的覆写配置模型与摘要结构。
//!
//! 轻量覆写配置以 `silex-instance.toml` 形式存放在各版本目录 `<mc_root>/versions/<id>/` 下，
//! 仅记录与全局策略不同的覆写项，保持与 PCL2 / HMCL 既有目录结构完全兼容。

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::InstanceIsolationOverride;
use crate::error::{CoreError, Result};
use crate::sys::fs::write_text_atomic;

/// 单版本覆写配置文件名（存放于 `<mc_root>/versions/<id>/` 目录下）。
pub const INSTANCE_CONFIG_FILE_NAME: &str = "silex-instance.toml";

/// 未覆写时的默认最小堆内存（`-Xms`，单位 MiB）。
pub const DEFAULT_MIN_MEMORY_MB: u32 = 512;

/// 未覆写时的默认最大堆内存（`-Xmx`，单位 MiB）。
pub const DEFAULT_MAX_MEMORY_MB: u32 = 2048;

/// 未覆写时的默认游戏窗口宽度（像素）。
pub const DEFAULT_WINDOW_WIDTH: u32 = 854;

/// 未覆写时的默认游戏窗口高度（像素）。
pub const DEFAULT_WINDOW_HEIGHT: u32 = 480;

/// 单版本轻量覆写配置（序列化为 `silex-instance.toml`）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct InstanceConfig {
    /// 单版本对全局版本隔离策略的覆写选项（方案 A 恒为隔离，默认状态省略序列化）。
    #[serde(default, skip_serializing_if = "is_default_isolation")]
    pub isolation: InstanceIsolationOverride,
    /// 单版本指定的 Java 可执行文件路径。
    #[serde(default)]
    pub java_path: Option<PathBuf>,
    /// 单版本最小堆内存覆写（`-Xms`，单位 MiB）。
    #[serde(default)]
    pub min_memory_mb: Option<u32>,
    /// 单版本最大堆内存覆写（`-Xmx`，单位 MiB）。
    #[serde(default)]
    pub max_memory_mb: Option<u32>,
    /// 单版本游戏窗口宽度覆写（像素）。
    #[serde(default)]
    pub window_width: Option<u32>,
    /// 单版本游戏窗口高度覆写（像素）。
    #[serde(default)]
    pub window_height: Option<u32>,
    /// 单版本附加自定义 JVM 参数列表。
    #[serde(default)]
    pub custom_jvm_args: Vec<String>,
}

impl InstanceConfig {
    /// 校验单版本覆写配置的合法性。
    ///
    /// 当内存配置为 `0`、`min_memory_mb > max_memory_mb` 或窗口宽高为 `0` 时，
    /// 返回 [`CoreError::InvalidConfig`]。
    pub fn validate(&self) -> Result<()> {
        if let Some(0) = self.min_memory_mb {
            return Err(CoreError::InvalidConfig {
                detail: "min_memory_mb must be greater than 0".to_owned(),
            });
        }
        if let Some(0) = self.max_memory_mb {
            return Err(CoreError::InvalidConfig {
                detail: "max_memory_mb must be greater than 0".to_owned(),
            });
        }
        if let (Some(min), Some(max)) = (self.min_memory_mb, self.max_memory_mb)
            && min > max
        {
            return Err(CoreError::InvalidConfig {
                detail: format!("min_memory_mb ({min}) cannot exceed max_memory_mb ({max})"),
            });
        }
        if let Some(0) = self.window_width {
            return Err(CoreError::InvalidConfig {
                detail: "window_width must be greater than 0".to_owned(),
            });
        }
        if let Some(0) = self.window_height {
            return Err(CoreError::InvalidConfig {
                detail: "window_height must be greater than 0".to_owned(),
            });
        }
        Ok(())
    }

    /// 将单版本覆写配置序列化为可读 TOML 文本。
    pub fn to_toml_string(&self) -> Result<String> {
        toml::to_string_pretty(self).map_err(|err| CoreError::InvalidConfig {
            detail: format!("failed to serialize instance config to toml: {err}"),
        })
    }

    /// 从 TOML 文本反序列化并校验单版本覆写配置。
    pub fn from_toml_str(raw: &str) -> Result<Self> {
        let config: Self = toml::from_str(raw).map_err(|err| CoreError::InvalidConfig {
            detail: format!("failed to parse instance config toml: {err}"),
        })?;
        config.validate()?;
        Ok(config)
    }

    /// 从指定版本目录加载 `silex-instance.toml`；文件不存在时返回默认配置。
    pub fn load_from_dir(version_dir: &Path) -> Result<Self> {
        let config_path = version_dir.join(INSTANCE_CONFIG_FILE_NAME);
        let raw = match fs::read_to_string(&config_path) {
            Ok(content) => content,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) if err.kind() == ErrorKind::InvalidData => {
                return Err(CoreError::InvalidConfig {
                    detail: format!("instance config is not valid utf-8: {err}"),
                });
            }
            Err(source) => return Err(io_err(&config_path, source)),
        };

        Self::from_toml_str(&raw)
    }

    /// 校验并以“临时文件写入 + `sync_all` + 原子重命名”方式持久化 `silex-instance.toml`。
    pub fn save_to_dir(&self, version_dir: &Path) -> Result<PathBuf> {
        self.validate()?;
        let content = self.to_toml_string()?;
        let target_path = version_dir.join(INSTANCE_CONFIG_FILE_NAME);
        write_text_atomic(&target_path, &content)?;
        Ok(target_path)
    }

    /// 按默认上下界解析最终生效的 `(min_memory_mb, max_memory_mb)`。
    ///
    /// - 仅覆写 `min_memory_mb` 且大于默认最大值时，自动提升 `max_memory_mb` 至 `min_memory_mb`。
    /// - 仅覆写 `max_memory_mb` 且小于默认最小值时，自动将 `min_memory_mb` 下调至 `max_memory_mb`。
    #[must_use]
    pub fn resolve_memory_bounds(&self) -> (u32, u32) {
        match (self.min_memory_mb, self.max_memory_mb) {
            (Some(min), Some(max)) => (min, max),
            (Some(min), None) => (min, DEFAULT_MAX_MEMORY_MB.max(min)),
            (None, Some(max)) => (DEFAULT_MIN_MEMORY_MB.min(max), max),
            (None, None) => (DEFAULT_MIN_MEMORY_MB, DEFAULT_MAX_MEMORY_MB),
        }
    }

    /// 为方案 A 独立实例生成最终生效设置（始终启用隔离并使用传入的 `game_dir`）。
    pub fn resolve_for_instance(&self, game_dir: PathBuf) -> Result<ResolvedInstanceSettings> {
        self.validate()?;
        let (min_memory_mb, max_memory_mb) = self.resolve_memory_bounds();

        Ok(ResolvedInstanceSettings {
            game_dir,
            isolated: true,
            java_path: self.java_path.clone(),
            min_memory_mb,
            max_memory_mb,
            window_width: self.window_width.unwrap_or(DEFAULT_WINDOW_WIDTH),
            window_height: self.window_height.unwrap_or(DEFAULT_WINDOW_HEIGHT),
            custom_jvm_args: self.custom_jvm_args.clone(),
        })
    }
}

/// 合并全局策略、默认启动值与单版本覆写后的最终生效配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedInstanceSettings {
    /// 最终传递给 `--gameDir` 的游戏工作目录。
    pub game_dir: PathBuf,
    /// 本实例最终是否启用版本隔离。
    pub isolated: bool,
    /// 最终选用的单版本自定义 Java 路径（为空时交由全局 Java 解析器匹配）。
    pub java_path: Option<PathBuf>,
    /// 最终生效的最小堆内存（`-Xms`，单位 MiB）。
    pub min_memory_mb: u32,
    /// 最终生效的最大堆内存（`-Xmx`，单位 MiB）。
    pub max_memory_mb: u32,
    /// 最终生效的游戏窗口宽度（像素）。
    pub window_width: u32,
    /// 最终生效的游戏窗口高度（像素）。
    pub window_height: u32,
    /// 最终生效的附加自定义 JVM 参数列表。
    pub custom_jvm_args: Vec<String>,
}

/// 扫描过程中被跳过或损坏的实例/版本目录记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedInstance {
    /// 被跳过的目录名。
    pub dir_name: String,
    /// 被跳过的目录完整路径。
    pub path: PathBuf,
    /// 跳过原因的诊断摘要。
    pub reason: String,
}

/// 判断隔离覆写是否为默认值（用于方案 A 省略冗余 `isolation` 字段序列化）。
fn is_default_isolation(value: &InstanceIsolationOverride) -> bool {
    *value == InstanceIsolationOverride::Inherit
}

/// 包装路径相关的标准 I/O 错误。
fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}
