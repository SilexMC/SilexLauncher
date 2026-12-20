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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{IsolationPolicy, ProxyConfig};
    use crate::net::MirrorPolicy;

    /// 临时测试目录 RAII 清理守卫。
    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(prefix: &str) -> Result<Self> {
            let dir = std::env::temp_dir().join(format!("silex-{prefix}-{}", Uuid::new_v4()));
            fs::create_dir_all(&dir).map_err(|source| io_err(&dir, source))?;
            Ok(Self(dir))
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn load_returns_default_when_config_missing() -> Result<()> {
        let guard = TempDirGuard::new("cfg-missing")?;
        let paths = LauncherPaths::from_root(guard.path());
        let store = ConfigStore::from_paths(&paths);

        let outcome = store.load()?;
        assert_eq!(outcome.status, ConfigLoadStatus::CreatedDefault);
        assert_eq!(
            outcome.config,
            AppConfig::with_default_minecraft_dir(paths.default_minecraft_dir())
        );
        assert!(!store.config_path().exists());
        Ok(())
    }

    #[test]
    fn save_and_load_roundtrip_and_overwrite_without_tmp_residue() -> Result<()> {
        let guard = TempDirGuard::new("cfg-roundtrip")?;
        let paths = LauncherPaths::from_root(guard.path());
        let store = ConfigStore::from_paths(&paths);

        let mut cfg = AppConfig::with_default_minecraft_dir(paths.default_minecraft_dir());
        cfg.max_concurrent_downloads = 16;
        cfg.proxy = ProxyConfig::Direct;
        store.save(&cfg)?;

        let first = store.load()?;
        assert_eq!(first.status, ConfigLoadStatus::Loaded);
        assert_eq!(first.config, cfg);

        cfg.isolation = IsolationPolicy::Shared;
        cfg.mirror = MirrorPolicy::OfficialOnly;
        cfg.max_concurrent_downloads = 64;
        store.save(&cfg)?;

        let second = store.load()?;
        assert_eq!(second.status, ConfigLoadStatus::Loaded);
        assert_eq!(second.config, cfg);

        for entry in fs::read_dir(&paths.config_dir).map_err(|s| io_err(&paths.config_dir, s))? {
            let entry = entry.map_err(|s| io_err(&paths.config_dir, s))?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            assert!(!name.ends_with(".tmp"), "unexpected tmp file: {name}");
        }
        Ok(())
    }

    #[test]
    fn load_recovers_from_corrupted_toml_and_creates_backup() -> Result<()> {
        let guard = TempDirGuard::new("cfg-corrupted")?;
        let paths = LauncherPaths::from_root(guard.path());
        let store = ConfigStore::from_paths(&paths);

        fs::create_dir_all(&paths.config_dir).map_err(|s| io_err(&paths.config_dir, s))?;
        let broken_content = "minecraft_dir = [invalid toml";
        fs::write(store.config_path(), broken_content)
            .map_err(|s| io_err(store.config_path(), s))?;

        let outcome = store.load()?;
        assert_eq!(
            outcome.config,
            AppConfig::with_default_minecraft_dir(paths.default_minecraft_dir())
        );

        match outcome.status {
            ConfigLoadStatus::RecoveredFromCorruption {
                backup_path,
                reason,
            } => {
                assert!(!reason.is_empty());
                assert!(backup_path.exists());
                let backed_up =
                    fs::read_to_string(&backup_path).map_err(|s| io_err(&backup_path, s))?;
                assert_eq!(backed_up, broken_content);
            }
            other => {
                return Err(CoreError::InvalidConfig {
                    detail: format!("expected RecoveredFromCorruption, got {other:?}"),
                });
            }
        }

        assert!(!store.config_path().exists());
        store.save(&outcome.config)?;
        let reloaded = store.load()?;
        assert_eq!(reloaded.status, ConfigLoadStatus::Loaded);
        assert_eq!(reloaded.config, outcome.config);
        Ok(())
    }
}
