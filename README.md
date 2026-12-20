# SilexLauncher

SilexMC 组织的 100% 纯 Rust Minecraft 桌面启动器：前端基于 GPUI + `gpui-kit`，核心引擎纯 Rust 零 UI 依赖，认证协议统一消费独立纯 Rust 认证库 `mc-authkit`。

> 当前处于 **v0.1 地基阶段**，聚焦原版与外置登录服的完整、安全、高可用启动闭环。

## 架构概览

| Crate | 定位 | 关键约束 |
| --- | --- | --- |
| [`crates/silex-core`](crates/silex-core) | 纯 Rust 核心启动器引擎 | 零 GPUI 依赖、`#![forbid(unsafe_code)]`、跨平台可编译 |
| [`crates/silex-app`](crates/silex-app) | GPUI + `gpui-kit 1.0` 桌面应用 | `TokioRuntime` 2A 桥接、`rust-i18n` v4（`zh-CN` / `en-US`） |
| [`crates/silex-cli`](crates/silex-cli) | 内部命令行调试壳 | 仅依赖 `silex-core`，跳过 GPUI 编译快速联调 |

## v0.1 核心目标

- **完整认证与凭据安全**：接入 `mc-authkit`（微软 Device Code / Auth Code PKCE / 静默续期、Yggdrasil / ALI 探测与多角色、离线 UUIDv3）；敏感令牌严格仅存入操作系统原生 Keyring（Windows 凭据管理器 / macOS Keychain / Linux Secret Service），绝不明文落盘。
- **国内玩家刚需内置**：默认开启版本隔离（支持三级覆写与兼容既有 `.minecraft`）、BMCLAPI 优先并自动回退官方源的多源 SHA1 校验下载器、`authlib-injector` 自动注入、以及覆盖启动命令与实时日志的统一 `LogSanitizer` 脱敏管线。
- **稳健的 Windows 优先基线**：自动探测系统 Java 并校验最低主版本；使用 `java.exe` + `CREATE_NO_WINDOW` 无黑窗完整采集日志，兼顾 UTF-8 与 GBK 编码容错。

## 本地开发与验证

研发期 `silex-core` 通过本地路径 `../MC-AuthKit` 消费 `mc-authkit`，请确保同级目录下已就位 `MC-AuthKit` 仓库。

```powershell
# 运行内部 CLI 调试诊断（不编译 GPUI）
cargo run -p silex-cli -- info

# 启动桌面端骨架窗口
cargo run -p silex-app

# 提交前全量门禁
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## 文档导航

工程化动态文档与 AI 协作规则见：

- [AGENTS.md](AGENTS.md)：仓库最高工程契约、动态同步协议与本地验证门禁
- [docs/README.md](docs/README.md)：文档总索引与动态文档治理规范
- [docs/architecture.md](docs/architecture.md)：三层分层、模块职责与 GPUI <-> Tokio 桥接设计
- [docs/status.md](docs/status.md)：v0.1 实现与验证进度活态看板
- [docs/decisions.md](docs/decisions.md)：已拍板架构决策记录（ADR）

## 许可证

本项目基于 [MIT License](LICENSE) 开源。
