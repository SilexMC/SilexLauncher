//! `silex-core`：SilexLauncher 的纯 Rust 核心启动器引擎。
//!
//! 本 crate 严格保持零 GPUI/UI 依赖与零 SQLite 依赖，按 4 大语义域组织：
//! - 运行底座域（[`platform`]）：应用配置与方案 A 目录布局（`config`）、共享网络与镜像下载（`net`）、跨平台 Java 探测（`java`）
//! - 身份与凭据域（[`auth`]）：账号编排与 OS Keyring 凭据存储抽象
//! - 游戏核心与运行域（[`game`]）：Minecraft 原版清单与安装（`minecraft`）、四大 Mod Loader 安装器（`loader`）、版本隔离与子进程托管（`launch`）
//! - 独立实例域（[`instance`]）：本地实例清单、扫描、覆写配置与单人世界存档 NBT 解析（`world`）
//!
//! 为兼顾既有调用方平滑过渡，顶层保留 `config` / `net` / `java` / `minecraft` / `loader` / `launch` / `mirror` / `sanitizer` 重导出。

#![forbid(unsafe_code)]

pub mod auth;
pub mod config;
pub mod error;
pub mod game;
pub mod instance;
pub mod java;
pub mod loader;
pub mod minecraft;
pub mod net;
pub mod platform;
pub mod skin;
pub mod sys;

pub use error::{CoreError, Result};
pub use game::launch;
pub use game::launch::sanitizer;
pub use net::mirror;
pub use platform::updater;
