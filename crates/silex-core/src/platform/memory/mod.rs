//! 过渡期兼容转发：实现已迁至 Layer 0 [`crate::sys::memory`]。

use std::path::Path;

use crate::platform::java::JavaArch;
pub use crate::sys::memory::*;

impl InstanceMemoryProfile {
    /// 扫描实例目录（`mods/` 与 `shaderpacks/`）并结合目标 Java 架构构建轻量负载画像。
    ///
    /// 目录不存在或无权限读取时安全回退为 0 / `false`，不会中断启动流程。
    pub fn from_instance_dir(instance_dir: &Path, java_arch: Option<JavaArch>) -> Self {
        Self::from_instance_dir_with_bitness(instance_dir, matches!(java_arch, Some(JavaArch::X86)))
    }
}
