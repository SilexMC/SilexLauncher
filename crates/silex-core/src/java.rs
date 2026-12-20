//! 跨平台 Java 运行时信息模型、主版本解析与探测接口。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};

/// Java 运行时目标架构。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JavaArch {
    /// 64 位 x86（`amd64` / `x86_64`）。
    X64,
    /// 64 位 ARM（`aarch64` / `arm64`）。
    Arm64,
    /// 32 位 x86。
    X86,
    /// 未知或未识别架构。
    Unknown,
}

/// 已探测到的单个 Java 运行时记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JavaInstallation {
    /// `java`（Windows 上优先指向 `java.exe` 以配合 `CREATE_NO_WINDOW` 完整捕获日志）可执行文件路径。
    pub executable: PathBuf,
    /// 原始版本字符串（例如 `"21.0.4"` 或 `"1.8.0_402"`）。
    pub raw_version: String,
    /// 解析后的主版本号（例如 `8`、`17`、`21`）。
    pub major_version: u32,
    /// 发行商名称（例如 `Eclipse Adoptium`、`Microsoft`、`Oracle`）。
    pub vendor: Option<String>,
    /// 运行时架构。
    pub arch: JavaArch,
}

impl JavaInstallation {
    /// 校验当前 Java 是否满足目标 Minecraft 版本的最低主版本要求。
    pub fn ensure_meets_minimum(&self, required_major: u32) -> Result<()> {
        if self.major_version < required_major {
            return Err(CoreError::JavaVersionMismatch {
                required: required_major,
                found: self.major_version,
            });
        }
        Ok(())
    }
}

/// 跨平台 Java 探测器接口。
pub trait JavaDetector: Send + Sync {
    /// 扫描当前系统并返回去重后的 Java 安装列表。
    fn detect(&self) -> Result<Vec<JavaInstallation>>;
}

/// 从 `JAVA_VERSION` 或 `java -version` 版本字符串中提取主版本号。
///
/// 兼容旧版 `"1.8.0_402"`（返回 `8`）与新版 `"17.0.12"` / `"21"` / `"21.0.4+7"`（返回 `17` / `21`）。
pub fn parse_java_major_version(raw: &str) -> Option<u32> {
    let cleaned = raw.trim().trim_matches('"');
    let mut parts = cleaned.split(['.', '_', '-', '+']);
    let first = parts.next()?.parse::<u32>().ok()?;
    if first == 1 {
        parts.next()?.parse::<u32>().ok()
    } else {
        Some(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_legacy_and_modern_java_versions() {
        assert_eq!(parse_java_major_version("1.8.0_402"), Some(8));
        assert_eq!(parse_java_major_version("\"1.8.0_392\""), Some(8));
        assert_eq!(parse_java_major_version("17.0.12+7"), Some(17));
        assert_eq!(parse_java_major_version("21"), Some(21));
        assert_eq!(parse_java_major_version("invalid"), None);
    }

    #[test]
    fn validates_minimum_major_version() {
        let java17 = JavaInstallation {
            executable: PathBuf::from("java"),
            raw_version: "17.0.12".to_owned(),
            major_version: 17,
            vendor: Some("Eclipse Adoptium".to_owned()),
            arch: JavaArch::X64,
        };
        assert!(java17.ensure_meets_minimum(17).is_ok());
        assert!(matches!(
            java17.ensure_meets_minimum(21),
            Err(CoreError::JavaVersionMismatch {
                required: 21,
                found: 17
            })
        ));
    }
}
