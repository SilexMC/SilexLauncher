//! 应用配置的原子持久化与损坏自愈存储。

use std::path::{Path, PathBuf};

use crate::error::Result;
use crate::platform::config::{AppConfig, LauncherPaths};
use crate::platform::fs::{
    TomlLoadResult, TomlParseError, load_toml_with_recovery, write_text_atomic,
};

/// 配置文件加载结果状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigLoadStatus {
    /// 从现有配置文件正常加载。
    Loaded,
    /// 配置文件不存在，返回默认配置（不自动写盘）。
    CreatedDefault,
    /// 配置文件损坏，已备份至 `.corrupted.bak` 并回退为默认配置。
    RecoveredFromCorruption {
        /// 损坏文件的备份路径。
        backup_path: PathBuf,
        /// 触发损坏恢复的底层诊断原因。
        reason: String,
    },
}

/// 配置文件加载输出，包含最终配置与加载状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigLoadOutcome {
    /// 生效的应用配置。
    pub config: AppConfig,
    /// 本次加载的状态说明。
    pub status: ConfigLoadStatus,
}

/// `config.toml` 持久化存储管理器。
#[derive(Debug, Clone)]
pub struct ConfigStore {
    config_path: PathBuf,
    default_minecraft_dir: PathBuf,
}

impl ConfigStore {
    /// 基于标准应用路径构造配置存储实例。
    pub fn from_paths(paths: &LauncherPaths) -> Self {
        Self::new(paths.config_file(), paths.default_minecraft_dir())
    }

    /// 使用指定的配置文件路径与默认游戏目录构造配置存储实例。
    pub fn new(config_path: PathBuf, default_minecraft_dir: PathBuf) -> Self {
        Self {
            config_path,
            default_minecraft_dir,
        }
    }

    /// 返回当前管理的配置文件路径。
    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    /// 加载配置文件；文件缺失时返回默认配置，内容损坏时自动备份并回退默认配置。
    pub fn load(&self) -> Result<ConfigLoadOutcome> {
        let result = load_toml_with_recovery(
            &self.config_path,
            |raw| {
                AppConfig::from_toml_str(raw)
                    .map_err(|err| TomlParseError::Corrupted(err.to_string()))
            },
            || self.default_config(),
        )?;

        Ok(match result {
            TomlLoadResult::Loaded(config) => ConfigLoadOutcome {
                config,
                status: ConfigLoadStatus::Loaded,
            },
            TomlLoadResult::CreatedDefault(config) => ConfigLoadOutcome {
                config,
                status: ConfigLoadStatus::CreatedDefault,
            },
            TomlLoadResult::Recovered {
                value,
                backup_path,
                reason,
            } => ConfigLoadOutcome {
                config: value,
                status: ConfigLoadStatus::RecoveredFromCorruption {
                    backup_path,
                    reason,
                },
            },
        })
    }

    /// 以“临时文件写入 + `sync_all` + 原子重命名”的方式持久化配置。
    pub fn save(&self, config: &AppConfig) -> Result<()> {
        let content = config.to_toml_string()?;
        write_text_atomic(&self.config_path, &content)
    }

    /// 构造默认应用配置。
    fn default_config(&self) -> AppConfig {
        AppConfig::with_default_minecraft_dir(self.default_minecraft_dir.clone())
    }
}
