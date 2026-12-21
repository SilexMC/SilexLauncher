//! Java 运行时信息模型与跨平台探测器接口。

use std::fmt;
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

impl JavaArch {
    /// 返回当前宿主操作系统的目标架构。
    pub fn current_host() -> Self {
        match std::env::consts::ARCH {
            "x86_64" => Self::X64,
            "aarch64" => Self::Arm64,
            "x86" => Self::X86,
            _ => Self::Unknown,
        }
    }

    /// 返回架构的简短标识字符串。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::X64 => "x64",
            Self::Arm64 => "arm64",
            Self::X86 => "x86",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for JavaArch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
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

    /// 判断当前 Java 是否与目标 Minecraft 所需的 Java 主版本兼容。
    ///
    /// - 当要求 Java 8 时，仅允许主版本精确为 8（禁止使用 Java 17/21 启动 1.8.9 导致崩溃）；
    /// - 当要求高于 Java 8 时，允许主版本大于或等于目标要求。
    pub const fn is_compatible_with(&self, required_major: u32) -> bool {
        if required_major == 8 {
            self.major_version == 8
        } else {
            self.major_version >= required_major
        }
    }

    /// 校验当前 Java 是否与目标 Minecraft 所需的 Java 主版本兼容。
    pub fn ensure_compatible_with(&self, required_major: u32) -> Result<()> {
        if self.is_compatible_with(required_major) {
            Ok(())
        } else {
            Err(CoreError::JavaVersionMismatch {
                required: required_major,
                found: self.major_version,
            })
        }
    }
}

/// 跨平台 Java 探测器接口。
pub trait JavaDetector: Send + Sync {
    /// 扫描当前系统并返回去重后的 Java 安装列表。
    fn detect(&self) -> Result<Vec<JavaInstallation>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_java(major: u32, raw: &str) -> JavaInstallation {
        JavaInstallation {
            executable: PathBuf::from("java"),
            raw_version: raw.to_owned(),
            major_version: major,
            vendor: Some("Eclipse Adoptium".to_owned()),
            arch: JavaArch::X64,
        }
    }

    #[test]
    fn validates_minimum_major_version() {
        let java17 = sample_java(17, "17.0.12");
        assert!(java17.ensure_meets_minimum(17).is_ok());
        assert!(matches!(
            java17.ensure_meets_minimum(21),
            Err(CoreError::JavaVersionMismatch {
                required: 21,
                found: 17
            })
        ));
    }

    #[test]
    fn validates_strict_java8_and_forward_modern_compatibility() {
        let java8 = sample_java(8, "1.8.0_402");
        let java17 = sample_java(17, "17.0.12");
        let java21 = sample_java(21, "21.0.4");

        assert!(java8.is_compatible_with(8));
        assert!(java8.ensure_compatible_with(8).is_ok());
        assert!(!java17.is_compatible_with(8));
        assert!(!java21.is_compatible_with(8));
        assert!(matches!(
            java21.ensure_compatible_with(8),
            Err(CoreError::JavaVersionMismatch {
                required: 8,
                found: 21
            })
        ));

        assert!(!java8.is_compatible_with(17));
        assert!(java17.is_compatible_with(17));
        assert!(java21.is_compatible_with(17));
        assert!(!java17.is_compatible_with(21));
        assert!(java21.is_compatible_with(21));
    }
}
