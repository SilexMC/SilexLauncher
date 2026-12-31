//! 游戏子进程异步托管、双流并发字节采集与实时脱敏管线门面。

mod process;
mod stream;

pub use process::{
    DEFAULT_LOG_CHANNEL_CAPACITY, LOG_DRAIN_TIMEOUT, ManagedInstanceTarget, ProcessExitStatus,
    ProcessHandle, SpawnedGameProcess, spawn_game_process, spawn_instance_process,
    spawn_managed_instance_process, spawn_managed_process,
};
pub use stream::{GameLogEvent, GameLogLevel, LogStream, MAX_LOG_LINE_BYTES, infer_log_level};
