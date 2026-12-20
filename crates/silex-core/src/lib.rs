//! `silex-core`：SilexLauncher 的纯 Rust 核心启动器引擎。
//!
//! 本 crate 严格保持零 GPUI/UI 依赖与全平台可编译，负责：
//! - 应用配置与目录隔离解析（[`config`]）
//! - 账号编排与 OS Keyring 凭据存储抽象（[`auth`]）
//! - 国内镜像源路由与自动回退策略（[`mirror`]）
//! - 跨平台 Java 探测与版本匹配（[`java`]）
//! - 版本隔离、`authlib-injector` 注入与启动契约（[`launch`]）
//! - 统一日志与启动命令敏感信息脱敏（[`sanitizer`]）

#![forbid(unsafe_code)]

pub mod auth;
pub mod config;
pub mod error;
pub mod java;
pub mod launch;
pub mod mirror;
pub mod sanitizer;

pub use error::{CoreError, Result};
