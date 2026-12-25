//! Maven 坐标（`group:artifact:version[:classifier][@ext]`）解析与相对路径映射。

use crate::error::{CoreError, Result};

/// 解析后的标准 Maven 坐标（`group:artifact:version[:classifier][@ext]`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MavenCoordinate {
    /// 组织名（如 `com.mojang`、`org.lwjgl`）。
    pub group: String,
    /// 工件名（如 `brigadier`、`lwjgl`）。
    pub artifact: String,
    /// 版本号（如 `1.0.18`、`3.3.3`）。
    pub version: String,
    /// 可选分类器（如 `natives-windows`、`natives-windows-arm64`）。
    pub classifier: Option<String>,
    /// 文件扩展名（默认 `jar`）。
    pub extension: String,
}

impl MavenCoordinate {
    /// 解析 Maven 坐标字符串，拒绝非法格式或路径穿越片段。
    pub fn parse(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        let (coord_part, extension) = match trimmed.rsplit_once('@') {
            Some((left, ext)) => {
                if ext.is_empty() || ext.contains(':') || ext.contains('/') || ext.contains('\\') {
                    return Err(CoreError::InvalidMetadata {
                        detail: format!("invalid maven extension in coordinate '{raw}'"),
                    });
                }
                (left, ext.to_owned())
            }
            None => (trimmed, "jar".to_owned()),
        };

        let parts: Vec<&str> = coord_part.split(':').collect();
        if !(parts.len() == 3 || parts.len() == 4) {
            return Err(CoreError::InvalidMetadata {
                detail: format!("invalid maven coordinate '{raw}': expected 3 or 4 segments"),
            });
        }

        let group = parts[0];
        let artifact = parts[1];
        let version = parts[2];
        let classifier = parts.get(3).copied();

        if group.is_empty()
            || artifact.is_empty()
            || version.is_empty()
            || classifier.is_some_and(str::is_empty)
        {
            return Err(CoreError::InvalidMetadata {
                detail: format!("empty segment in maven coordinate '{raw}'"),
            });
        }

        for segment in parts {
            if segment.contains('/') || segment.contains('\\') || segment.contains("..") {
                return Err(CoreError::InvalidMetadata {
                    detail: format!("unsafe path segment in maven coordinate '{raw}'"),
                });
            }
        }

        Ok(Self {
            group: group.to_owned(),
            artifact: artifact.to_owned(),
            version: version.to_owned(),
            classifier: classifier.map(str::to_owned),
            extension,
        })
    }

    /// 克隆坐标并替换为指定的 `classifier`（用于旧版 `natives` 映射表）。
    pub fn with_classifier(&self, classifier: impl Into<String>) -> Self {
        let mut cloned = self.clone();
        cloned.classifier = Some(classifier.into());
        cloned
    }

    /// 转换为标准相对路径（POSIX 斜杠分隔，例如 `com/mojang/brigadier/1.0.18/brigadier-1.0.18.jar`）。
    pub fn relative_path(&self) -> String {
        let group_path = self.group.replace('.', "/");
        let file_name = match &self.classifier {
            Some(cls) => format!(
                "{}-{}-{}.{}",
                self.artifact, self.version, cls, self.extension
            ),
            None => format!("{}-{}.{}", self.artifact, self.version, self.extension),
        };
        format!(
            "{group_path}/{}/{}/{file_name}",
            self.artifact, self.version
        )
    }

    /// 返回用于版本继承覆盖与去重的 Maven 键（`group:artifact[:classifier]`）。
    pub fn override_key(&self) -> String {
        match &self.classifier {
            Some(cls) => format!("{}:{}:{cls}", self.group, self.artifact),
            None => format!("{}:{}", self.group, self.artifact),
        }
    }

    /// 判断当前坐标的 `classifier` 是否属于新版独立 natives 库（如 `natives-windows`）。
    pub fn is_native_classifier(&self) -> bool {
        self.classifier
            .as_deref()
            .is_some_and(|cls| cls.starts_with("natives-"))
    }
}
