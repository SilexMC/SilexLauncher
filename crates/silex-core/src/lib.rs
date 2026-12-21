//! `silex-core`：SilexLauncher 的纯 Rust 核心启动器引擎。
//!
//! 本 crate 严格保持零 GPUI/UI 依赖与全平台可编译，负责：
//! - 应用配置与目录隔离解析（[`config`]）
//! - 账号编排与 OS Keyring 凭据存储抽象（[`auth`]）
//! - 网络与国内镜像源路由、自动回退策略（[`net`] / [`mirror`]）
//! - 跨平台 Java 探测与版本匹配（[`java`]）
//! - Minecraft 原版清单、版本元数据与依赖解析（[`minecraft`]）
//! - 本地已安装版本/实例扫描与单版本覆写配置（[`instance`]）
//! - 版本隔离、`authlib-injector` 注入、统一脱敏与启动契约（[`launch`] / [`sanitizer`]）

#![forbid(unsafe_code)]

pub mod auth;
pub mod config;
pub mod error;
pub mod instance;
pub mod java;
pub mod launch;
pub mod minecraft;
pub mod net;

pub use error::{CoreError, Result};
pub use launch::sanitizer;
pub use net::mirror;
