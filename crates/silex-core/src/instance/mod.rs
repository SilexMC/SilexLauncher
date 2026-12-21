//! 本地已安装版本/实例扫描与单版本覆写配置域。
//!
//! 负责兼容扫描 `<mc_root>/versions/` 下的本地版本元数据，以及 `silex-instance.toml`
//! 单版本覆写配置的原子读写与全局策略合并解析。

pub mod model;
pub mod scanner;

pub use model::{
    DEFAULT_MAX_MEMORY_MB, DEFAULT_MIN_MEMORY_MB, DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH,
    INSTANCE_CONFIG_FILE_NAME, InstanceConfig, InstanceSummary, ResolvedInstanceSettings,
};
pub use scanner::{ScanInstancesReport, SkippedInstance, load_instance, scan_instances};
