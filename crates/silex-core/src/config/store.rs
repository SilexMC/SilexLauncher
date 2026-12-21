//! 应用配置的原子持久化与损坏自愈存储。

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use uuid::Uuid;

use crate::config::{AppConfig, LauncherPaths};
use crate::error::{CoreError, Result};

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
        let raw = match fs::read_to_string(&self.config_path) {
            Ok(content) => content,
            Err(err) if err.kind() == ErrorKind::NotFound => {
                return Ok(ConfigLoadOutcome {
                    config: self.default_config(),
                    status: ConfigLoadStatus::CreatedDefault,
                });
            }
            Err(err) if err.kind() == ErrorKind::InvalidData => {
                return self.recover_from_corruption(err.to_string());
            }
            Err(source) => return Err(io_err(&self.config_path, source)),
        };

        match AppConfig::from_toml_str(&raw) {
            Ok(config) => Ok(ConfigLoadOutcome {
                config,
                status: ConfigLoadStatus::Loaded,
            }),
            Err(err) => self.recover_from_corruption(err.to_string()),
        }
    }

    /// 以“临时文件写入 + `sync_all` + 原子重命名”的方式持久化配置。
    pub fn save(&self, config: &AppConfig) -> Result<()> {
        let content = config.to_toml_string()?;

        if let Some(parent) = self.config_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|source| io_err(parent, source))?;
        }

        let tmp_path = temp_file_path(&self.config_path);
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

        if let Err(source) = fs::rename(&tmp_path, &self.config_path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(io_err(&self.config_path, source));
        }

        Ok(())
    }

    /// 构造默认应用配置。
    fn default_config(&self) -> AppConfig {
        AppConfig::with_default_minecraft_dir(self.default_minecraft_dir.clone())
    }

    /// 将损坏的配置文件备份为 `<原文件名>.corrupted.bak` 并返回默认配置。
    fn recover_from_corruption(&self, reason: String) -> Result<ConfigLoadOutcome> {
        let backup_path = corrupted_backup_path(&self.config_path);
        if let Err(source) = fs::remove_file(&backup_path)
            && source.kind() != ErrorKind::NotFound
        {
            return Err(io_err(&backup_path, source));
        }

        fs::rename(&self.config_path, &backup_path)
            .map_err(|source| io_err(&self.config_path, source))?;

        Ok(ConfigLoadOutcome {
            config: self.default_config(),
            status: ConfigLoadStatus::RecoveredFromCorruption {
                backup_path,
                reason,
            },
        })
    }
}

/// 包装路径相关的标准 I/O 错误。
fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// 生成同目录下的唯一临时文件路径。
fn temp_file_path(config_path: &Path) -> PathBuf {
    let file_name = config_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("config.toml");
    let tmp_name = format!(".{file_name}.{}.tmp", Uuid::new_v4());
    match config_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(tmp_name),
        _ => PathBuf::from(tmp_name),
    }
}

/// 生成损坏配置文件对应的 `.corrupted.bak` 备份路径。
fn corrupted_backup_path(config_path: &Path) -> PathBuf {
    let mut backup = config_path.as_os_str().to_os_string();
    backup.push(".corrupted.bak");
    PathBuf::from(backup)
}
