//! 本地已安装版本/实例的覆写配置模型与摘要结构。
//!
//! 轻量覆写配置以 `silex-instance.toml` 形式存放在各版本目录 `<mc_root>/versions/<id>/` 下，
//! 仅记录与全局策略不同的覆写项，保持与 PCL2 / HMCL 既有目录结构完全兼容。

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::IsolationPolicy;
use crate::error::{CoreError, Result};
use crate::launch::isolation::{InstanceIsolationOverride, resolve_game_dir};
use crate::minecraft::VersionType;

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
    /// 单版本对全局版本隔离策略的覆写选项。
    #[serde(default)]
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

        let config = Self::from_toml_str(&raw)?;
        config.validate()?;
        Ok(config)
    }

    /// 校验并以“临时文件写入 + `sync_all` + 原子重命名”方式持久化 `silex-instance.toml`。
    pub fn save_to_dir(&self, version_dir: &Path) -> Result<PathBuf> {
        self.validate()?;
        let content = self.to_toml_string()?;

        fs::create_dir_all(version_dir).map_err(|source| io_err(version_dir, source))?;

        let target_path = version_dir.join(INSTANCE_CONFIG_FILE_NAME);
        let tmp_path = temp_file_path(version_dir);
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

    /// 合并全局隔离策略、默认启动参数与当前单版本覆写配置，生成最终生效设置。
    ///
    /// - 仅覆写 `min_memory_mb` 且大于默认最大值时，自动提升 `max_memory_mb` 至 `min_memory_mb`。
    /// - 仅覆写 `max_memory_mb` 且小于默认最小值时，自动将 `min_memory_mb` 下调至 `max_memory_mb`。
    pub fn resolve(
        &self,
        mc_root: &Path,
        version_id: &str,
        global_policy: IsolationPolicy,
    ) -> Result<ResolvedInstanceSettings> {
        self.validate()?;

        let isolated = match self.isolation {
            InstanceIsolationOverride::Inherit => {
                matches!(global_policy, IsolationPolicy::Isolated)
            }
            InstanceIsolationOverride::ForceIsolated => true,
            InstanceIsolationOverride::ForceShared => false,
        };
        let game_dir = resolve_game_dir(mc_root, version_id, global_policy, self.isolation);

        let (min_memory_mb, max_memory_mb) = match (self.min_memory_mb, self.max_memory_mb) {
            (Some(min), Some(max)) => (min, max),
            (Some(min), None) => (min, DEFAULT_MAX_MEMORY_MB.max(min)),
            (None, Some(max)) => (DEFAULT_MIN_MEMORY_MB.min(max), max),
            (None, None) => (DEFAULT_MIN_MEMORY_MB, DEFAULT_MAX_MEMORY_MB),
        };

        Ok(ResolvedInstanceSettings {
            game_dir,
            isolated,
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

/// 本地已安装版本/实例的扫描摘要信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceSummary {
    /// 版本目录名 / 实例唯一 ID。
    pub id: String,
    /// 版本目录路径（`<mc_root>/versions/<id>`）。
    pub version_dir: PathBuf,
    /// 版本元数据 JSON 路径（`<mc_root>/versions/<id>/<id>.json`）。
    pub version_json_path: PathBuf,
    /// 客户端本体 JAR 路径（`<mc_root>/versions/<id>/<id>.jar`）。
    pub client_jar_path: PathBuf,
    /// 客户端本体 JAR 文件是否已存在于本地。
    pub has_client_jar: bool,
    /// 版本发布类型（如 `release` / `snapshot`）。
    pub version_type: Option<VersionType>,
    /// 游戏主入口类名（如 `net.minecraft.client.main.Main`）。
    pub main_class: String,
    /// 继承的父版本 ID（若为 Mod Loader 派生版本）。
    pub inherits_from: Option<String>,
    /// 该版本要求的最低 Java 主版本号。
    pub required_java_major: u32,
    /// 版本发布时间（ISO-8601 字符串，用于实例列表排序）。
    pub release_time: Option<String>,
    /// 按全局策略与单版本覆写解析出的最终 `--gameDir`。
    pub game_dir: PathBuf,
    /// 按全局策略与单版本覆写解析出的最终隔离状态。
    pub isolated: bool,
    /// 从同目录加载的单版本覆写配置。
    pub config: InstanceConfig,
}

/// 包装路径相关的标准 I/O 错误。
fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// 在版本目录下生成唯一的临时文件路径。
fn temp_file_path(version_dir: &Path) -> PathBuf {
    let tmp_name = format!(".{INSTANCE_CONFIG_FILE_NAME}.{}.tmp", Uuid::new_v4());
    version_dir.join(tmp_name)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn load_from_dir_returns_default_when_missing() -> Result<()> {
        let guard = TempDirGuard::new("inst-missing")?;
        let loaded = InstanceConfig::load_from_dir(guard.path())?;
        assert_eq!(loaded, InstanceConfig::default());
        Ok(())
    }

    #[test]
    fn save_and_load_roundtrip_atomically_without_tmp_residue() -> Result<()> {
        let guard = TempDirGuard::new("inst-roundtrip")?;
        let mut cfg = InstanceConfig {
            isolation: InstanceIsolationOverride::ForceShared,
            java_path: Some(PathBuf::from("C:/Java/jdk-21/bin/javaw.exe")),
            min_memory_mb: Some(1024),
            max_memory_mb: Some(4096),
            window_width: Some(1280),
            window_height: Some(720),
            custom_jvm_args: vec!["-XX:+UseG1GC".to_owned()],
        };

        let saved_path = cfg.save_to_dir(guard.path())?;
        assert_eq!(saved_path, guard.path().join(INSTANCE_CONFIG_FILE_NAME));
        assert_eq!(InstanceConfig::load_from_dir(guard.path())?, cfg);

        cfg.isolation = InstanceIsolationOverride::ForceIsolated;
        cfg.max_memory_mb = Some(6144);
        cfg.save_to_dir(guard.path())?;
        assert_eq!(InstanceConfig::load_from_dir(guard.path())?, cfg);

        for entry in fs::read_dir(guard.path()).map_err(|s| io_err(guard.path(), s))? {
            let entry = entry.map_err(|s| io_err(guard.path(), s))?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            assert!(!name.ends_with(".tmp"), "unexpected tmp file: {name}");
        }
        Ok(())
    }

    #[test]
    fn validate_rejects_invalid_memory_and_window_dimensions() -> Result<()> {
        let guard = TempDirGuard::new("inst-invalid")?;

        let cases = [
            InstanceConfig {
                min_memory_mb: Some(4096),
                max_memory_mb: Some(2048),
                ..InstanceConfig::default()
            },
            InstanceConfig {
                min_memory_mb: Some(0),
                ..InstanceConfig::default()
            },
            InstanceConfig {
                max_memory_mb: Some(0),
                ..InstanceConfig::default()
            },
            InstanceConfig {
                window_width: Some(0),
                ..InstanceConfig::default()
            },
            InstanceConfig {
                window_height: Some(0),
                ..InstanceConfig::default()
            },
        ];

        for invalid in cases {
            assert!(matches!(
                invalid.validate(),
                Err(CoreError::InvalidConfig { .. })
            ));
            assert!(matches!(
                invalid.save_to_dir(guard.path()),
                Err(CoreError::InvalidConfig { .. })
            ));
            assert!(matches!(
                invalid.resolve(Path::new("mc_root"), "1.21.4", IsolationPolicy::Isolated),
                Err(CoreError::InvalidConfig { .. })
            ));
        }

        let bad_toml = "min_memory_mb = 4096\nmax_memory_mb = 1024\n";
        assert!(matches!(
            InstanceConfig::from_toml_str(bad_toml),
            Err(CoreError::InvalidConfig { .. })
        ));
        Ok(())
    }

    #[test]
    fn resolve_merges_global_isolation_and_memory_bounds() -> Result<()> {
        let root = Path::new("mc_root");

        let inherit_cfg = InstanceConfig::default();
        let res_iso = inherit_cfg.resolve(root, "1.21.4", IsolationPolicy::Isolated)?;
        assert!(res_iso.isolated);
        assert_eq!(res_iso.game_dir, root.join("versions").join("1.21.4"));
        assert_eq!(res_iso.min_memory_mb, DEFAULT_MIN_MEMORY_MB);
        assert_eq!(res_iso.max_memory_mb, DEFAULT_MAX_MEMORY_MB);
        assert_eq!(res_iso.window_width, DEFAULT_WINDOW_WIDTH);
        assert_eq!(res_iso.window_height, DEFAULT_WINDOW_HEIGHT);

        let res_shared = inherit_cfg.resolve(root, "1.21.4", IsolationPolicy::Shared)?;
        assert!(!res_shared.isolated);
        assert_eq!(res_shared.game_dir, root);

        let force_shared = InstanceConfig {
            isolation: InstanceIsolationOverride::ForceShared,
            min_memory_mb: Some(4096),
            ..InstanceConfig::default()
        };
        let resolved_force_shared =
            force_shared.resolve(root, "1.21.4", IsolationPolicy::Isolated)?;
        assert!(!resolved_force_shared.isolated);
        assert_eq!(resolved_force_shared.game_dir, root);
        assert_eq!(resolved_force_shared.min_memory_mb, 4096);
        assert_eq!(resolved_force_shared.max_memory_mb, 4096);

        let force_isolated = InstanceConfig {
            isolation: InstanceIsolationOverride::ForceIsolated,
            max_memory_mb: Some(256),
            ..InstanceConfig::default()
        };
        let resolved_force_iso = force_isolated.resolve(root, "1.8.9", IsolationPolicy::Shared)?;
        assert!(resolved_force_iso.isolated);
        assert_eq!(
            resolved_force_iso.game_dir,
            root.join("versions").join("1.8.9")
        );
        assert_eq!(resolved_force_iso.min_memory_mb, 256);
        assert_eq!(resolved_force_iso.max_memory_mb, 256);
        Ok(())
    }
}
