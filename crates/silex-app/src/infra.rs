//! `silex-app` L0 基础设施层。
//!
//! 收敛与具体业务域及视图渲染完全解耦的底层能力：
//! - `allocator`：进程级堆分配器调优与空闲页回收封装；
//! - `assets`：运行时图标与矢量资产源；
//! - `config`：桌面应用层公开配置解析；
//! - `i18n`：桌面端多语言管理与探测；
//! - `network`：共享 HTTP 客户端与社区图片缓存服务构造；
//! - `runtime`：GPUI 与 Tokio 运行时桥接及高频事件节流通道。
//!
//! 本模块严禁反向依赖上层状态域、功能模块、外壳或视图代码。

pub(crate) mod allocator;
pub(crate) mod assets;
pub(crate) mod config;
pub(crate) mod i18n;
pub(crate) mod network;
pub(crate) mod runtime;
