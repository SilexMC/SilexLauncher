//! `silex-core`：SilexLauncher 的纯 Rust 核心启动器引擎。
//!
//! 本 crate 严格保持零 GPUI/UI 依赖与零 SQLite 依赖，按 Layer 0~4 单向分层扁平组织为
//! `error` 与 11 个核心语义域：
//! - Layer 0 基础设施：[`sys`]（原子文件、内存画像、日志脱敏与编码解码）
//! - Layer 1 运行底座：[`net`]（共享网络、镜像源与下载校验）、[`java`]（跨平台 Java 探测）、
//!   [`config`]（应用配置与方案 A 目录布局）
//! - Layer 2 身份与外观：[`auth`]（账号编排与凭据存储抽象）、[`skin`]（本地皮肤库）
//! - Layer 3 游戏与实例：[`minecraft`]（原版清单与安装）、[`loader`]（四大 Mod Loader 安装器）、
//!   [`instance`]（独立实例清单、扫描、覆写配置与世界存档 NBT 解析）
//! - Layer 4 顶层编排：[`launch`]（启动命令组装、离线皮肤服务与子进程托管）、
//!   [`updater`]（手动检查更新与跨平台自更新）

#![forbid(unsafe_code)]

pub mod error;
pub mod sys;

pub mod config;
pub mod java;
pub mod net;

pub mod auth;
pub mod skin;

pub mod instance;
pub mod loader;
pub mod minecraft;

pub mod launch;
pub mod updater;

pub use error::{CoreError, Result, VaultErrorKind};
