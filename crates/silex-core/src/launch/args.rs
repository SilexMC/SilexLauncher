//! JVM 与游戏启动参数模板引擎门面。

mod builder;
mod template;

pub use builder::{
    DEFAULT_LAUNCHER_NAME, LaunchAuthContext, LaunchCommand, LaunchOptions, build_launch_command,
};
