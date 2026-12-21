# 已知坑点与避坑清单

本文件记录已证实的 GPUI、Windows 平台、Minecraft 协议与安全坑点，避免在迭代中反复踩坑。

## 1. `gpui-kit 1.0` 与旧版 `gpui-tokio-bridge` 版本冲突

`gpui-kit 1.0.0` 精确锁定 `gpui = "=0.3.0"`，而 crates.io 上的 `gpui-tokio-bridge 0.1.0` 仍依赖 `gpui = "0.2.2"`，混用会导致双份 `gpui` 类型冲突。因此本项目采用方案 2A，在 `crates/silex-app/src/runtime.rs` 中直接基于 `gpui_kit::*` 维护极简 `TokioRuntime` 桥接。

## 2. 统一通过 `gpui_kit` 门面消费 GPUI 与组件

`gpui-kit` 通过重导出提供完整 GPUI API（`gpui_kit::*`）以及配套组件与图标资源（`gpui_kit::assets::Assets`）。不要在 `silex-app/Cargo.toml` 中额外声明独立的 `gpui` 依赖，且初始化窗口前必须调用 `.with_assets(gpui_kit::assets::Assets)` 与 `gpui_kit::init(cx)`，否则内置组件图标会渲染为空白。

## 3. GPUI 高频异步流严禁逐条 `cx.notify()`

下载引擎的字节进度或游戏启动期每秒数百行的日志若逐条触发 `cx.notify()`，会导致主线程 120 FPS 重绘风暴并拖慢渲染。必须由桥接层按 50–100 ms 时间片批量聚合状态后再通知视图刷新。

## 4. Windows 下 `javaw.exe` 丢失标准输出与 GBK 乱码

在 Windows 上直接启动 `javaw.exe` 可能导致部分 JVM 早期异常无法写入捕获管道；而老版本 Minecraft 在中文 Windows 下可能输出 GBK 编码日志。启动器统一优先使用 `java.exe` + `CREATE_NO_WINDOW`（`0x0800_0000`），并在行读取器中实现 UTF-8 优先、GBK 回退解码。

## 5. BMCLAPI 请求规范与失败回退

BMCLAPI 对缺失或伪造 `User-Agent` 及极端高并发请求会触发限流（HTTP 429/403）。下载客户端必须发送规范的 `User-Agent: SilexLauncher/<version>`，限制默认并发数，并在遇到 404/429/5xx/校验失败时自动回退至 Mojang 官方源。

## 6. `mc-authkit` 协议前置避坑

微软自定义 Azure App `RpsTicket` 的 `d=` 前缀、XSTS HTTP 401 `XErr` 解析、ALI 相对路径重定向与 `prefetched` 原文 Base64 编码等细节已由 `mc-authkit` 处理，完整坑点见 `../MC-AuthKit/docs/pitfalls.md`。

## 7. Debug 模式下的 GPUI 渲染帧率

全 Debug 编译下 `gpui-kit` 及其图形依赖未优化会导致调试窗口明显掉帧。根 `Cargo.toml` 必须保留 `[profile.dev.package."*"] opt-level = 2`，在不牺牲本仓增量编译速度的前提下保证开发期 UI 流畅。

## 8. `gpui-kit 1.0` 要求 Rust 1.100+ 稳定版

`gpui-macros 0.3.0` 与 `gpui-pre-macros 0.3.16` 使用了在 Rust `1.100` 稳定的 `str::trim_prefix`（`trim_prefix_suffix`）。若使用低于 `1.100` 的工具链（如 `1.99.0`）编译 `silex-app` 会报 `E0658`；开发环境与 CI 需保持 `rustup update stable`（`>= 1.100`）。

## 9. Windows 凭据管理器单条 2560 字节硬上限

Windows Credential Manager 的单条 `CredentialBlob` 存在 2560 字节硬上限，而微软 OAuth2 的 `access_token` / `refresh_token` 合并存储或单条超长 JWT 极易超限导致写入失败。`OsKeyringVault` 通过将 `access_token`、`refresh_token`、`client_token` 独立分键，并按 1024 字节定长分片（`<record_id>:<field>:meta` + `<record_id>:<field>:<index>`）彻底规避该限制；覆写与删除时必须联动清理全部历史分片，防止孤儿凭据残留。

## 10. MC 1.8.9 等老版本严禁向上回退至 Java 17/21

MC 1.8.9 等早期版本（含缺失 `javaVersion` 字段的旧版清单）强依赖 Java 8 的 `URLClassLoader` 内部实现与反射行为，在 Java 9+ 模块化运行时（如 Java 17/21）下会直接崩溃。因此 Java 版本匹配必须对 Java 8 执行严格精确匹配，禁止向上回退至高版本；仅对 Java > 8 的现代版本允许在无精确匹配时受控回退至最小兼容高版本。
