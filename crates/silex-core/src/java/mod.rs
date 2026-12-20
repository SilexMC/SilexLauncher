//! 跨平台 Java 运行时信息模型、主版本解析与探测接口。

pub mod model;
pub mod version;

pub use model::{JavaArch, JavaDetector, JavaInstallation};
pub use version::parse_java_major_version;
