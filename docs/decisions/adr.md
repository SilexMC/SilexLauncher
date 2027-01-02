# 架构决策记录（ADR）

本文件以精炼条目沉淀 `SilexLauncher` 已拍板的核心技术决策与约束依据。

## ADR-001：初始 3-Crate 分层（已取代）

- **状态**：已被 ADR-008 与 ADR-013 取代（原调试壳 `silex-cli` 已移除，现行结构为 4-Crate 单向 DAG）。

## ADR-002：内置极简 GPUI <-> Tokio 桥接层

- **状态**：已采纳
- **决策**：在 `silex-app/src/infra/runtime.rs` 自维护极简 `TokioRuntime` 桥接层，直接包裹多线程 Tokio Runtime 并提供 Drop 自动 `abort` 的 `spawn` 封装与 60 ms 节流合流，不引入第三方 `gpui-tokio-bridge`。
- **依据**：`gpui-kit` 锁定 `gpui = "=0.3.0"` 且无内置 Tokio 桥；社区桥接存在 `gpui` 版本冲突；单线程异步桥无法满足高并发下载与实时日志采流吞吐需求。

## ADR-003：凭据存储严格仅使用 OS Keyring

- **状态**：已采纳
- **决策**：所有敏感认证令牌（`access_token`、`refresh_token`、`client_token`）仅经由 `CredentialVault` 存入操作系统原生凭据库（Windows 凭据管理器 / macOS Keychain / Linux Secret Service）；严禁明文文件回退。
- **依据**：安全优先。极端无 Keyring 环境下仅允许本次会话内存态运行并明确提示用户；便携模式加密保险库暂缓，按需独立设计。

## ADR-004：Azure App `client_id` 由应用层注入，核心层零硬编码

- **状态**：已采纳
- **决策**：`silex-core` 要求调用方显式传入 `client_id`；`silex-app` 内置 SilexLauncher 官方默认公开 ID（`c7ed5fd1-6fc9-4702-a507-748d25bb1e8b`），并支持运行期与编译期 `SILEX_MS_CLIENT_ID` 覆写；严禁引入 `client_secret`。
- **依据**：桌面端属于 OAuth 2.0 Public Client，公开 `client_id` 非机密；同时保留社区 Fork 与测试环境无痛替换能力。

## ADR-005：国内玩家刚需内置于核心引擎

- **状态**：已采纳
- **决策**：`silex-core` 原生内置独立版本隔离、`MirrorProvider` 域级镜像路由（BMCLAPI / MCIM 优先 + 官方源兜底）、`authlib-injector` 自动注入与 `LogSanitizer` 统一脱敏管线。
- **依据**：将下载可用性、多实例隔离、外置登录与社区求助防泄密作为一等公民能力内建，减少外部配置负担。

## ADR-006：简体中文仓内工程资产 + `rust-i18n` v4 多语言 UI

- **状态**：已采纳
- **决策**：仓内文档、注释与 Conventional Commits 全部采用简体中文并严禁 Emoji；UI 使用与 `gpui-kit` 同构的 `rust-i18n` v4，当前内置 `zh-CN`、`zh-TW`、`en-US`、`ja-JP`、`ru-RU`、`es-ES`、`pt-BR` 7 种语言，键集与占位符一致性由 `xtask` 强制校验。
- **依据**：降低中文协作与维护阻力，同时保证桌面端多语言扩展零漂移。

## ADR-007：原创“燧石极简”视觉体系与独立脱敏日志窗口

- **状态**：已采纳
- **决策**：采用原创的“燧石极简（Flint & Slate）”设计体系——`56px` 一体化胶囊顶栏、暗色优先板岩基底配亮暗双模与 8 强调色切换、首页非对称双岛启动台、独立账号浮层（无全屏账号页）以及通过 `gpui_kit::open_window` 落地的独立实时脱敏日志窗口（跨窗共享日志实体）。详见 [../reference/specs/ui-design.md](../reference/specs/ui-design.md)。
- **依据**：建立高辨识度原创视觉轮廓，同时保证 GPUI 跨平台流畅度与诊断日志独立查阅体验。

## ADR-008：独立实例仓与 XMCL 式全局内容寻址硬链接资源库

- **状态**：已采纳（Workspace 分层部分由 ADR-013 收敛为 4-Crate）
- **决策**：
  1. 将内容生态（CAS 硬链接、SQLite 索引、缓存、Modrinth、MCMOD、`.mrpack`）独立为 `silex-content`，保持 `silex-core` 零 SQLite。
  2. 采用同盘统一根目录布局：将 `shared/{assets,libraries,versions,runtimes}`、`resources/{blobs,index.db}`、`instances/<instance_id>/` 收敛在同一 `<silex_root>` 下，彻底移除“全局不隔离”运行模式（读取旧配置时容错兼容）；同盘优先使用硬链接，跨卷降级为可写句柄原子复制，`blobs/` 只读保护防污染，手动拖入资源自动纳管去重。
- **依据**：防止 `silex-core` 膨胀，同时通过天然同盘布局确保 Windows 免管理员权限命中硬链接，兼顾多实例彻底隔离与跨实例零双倍磁盘占用。

## ADR-009：纯 Rust CPU 软光栅 3D 皮肤引擎（`silex-skin`）与离线本地皮肤服务

- **状态**：已采纳
- **决策**：设立独立 crate `crates/silex-skin`（`#![forbid(unsafe_code)]`，零 GPUI/异步依赖），并在根 `Cargo.toml` 的 `dev` 与 `release` 下均配置 `opt-level = 3`；离线账号绑定本地皮肤时，经由 `silex-core` 启动本地回环 `127.0.0.1:0` Yggdrasil 服务并配合 `authlib-injector` 注入游戏。
- **依据**：规避重型 3D GPU 管线与跨平台着色器兼容问题，同时保证衣柜实时预览帧率与离线账号局内皮肤渲染一致。

## ADR-010：`silex-app` 采用 `mimalloc` 全局分配器

- **状态**：已采纳
- **决策**：`crates/silex-app/src/main.rs` 显式启用 `mimalloc::MiMalloc` 作为 `#[global_allocator]`，并在合适时机执行安全空闲页归还。
- **依据**：降低 GPUI 高频 UI 分配、图片解码与软光栅帧缓冲场景下的分配器开销与常驻内存。

## ADR-011：内置 GitHub Release 自更新与托管 Java 运行时下载

- **状态**：已采纳
- **决策**：`silex-core/src/updater/` 实现基于 GitHub Releases 的版本检查、下载、SHA-256 校验与跨平台原子替换（启动时自动清理旧二进制）；`silex-core/src/java/runtime/` 支持从 Adoptium / Zulu / Mojang 托管下载 Java 运行时至 `shared/runtimes/`。
- **依据**：降低用户手工寻找合适 Java 版本与跟进启动器版本的门槛。

## ADR-012：远程资源缓存 v3 智能化治理

- **状态**：已采纳
- **决策**：
  1. 零新增依赖复用 `flate2`，对 `>= 1024B` 载荷采用自适应 Raw Deflate 透明压缩与损坏自愈；
  2. Modrinth 版本拉取统一请求 `include_changelog=false` 并在写盘前防御性剥离 `changelog`，不展示模组更新日志以消除存储膨胀；
  3. 实施分类隔离配额 + `100% / 85%` 滞后高低水位 + `2 MiB` 单条准入上限 + 价值感知与 `pinned` 实例保活淘汰；
  4. WAL 读写连接分离 + 内存合并 LRU Touch + 图标 HTTP 304 复用闭环；
  5. 社区列表悬停预取仅入有界内存热槽、绝不直接写盘，结合 L1 热缓存、详情单飞去重、离线 Stale-If-Error 降级与哈希负缓存。
- **依据**：在零新增依赖前提下同时解决缓存膨胀、SQLite 写锁竞争、悬停写放大与弱网退化问题。详见 [../reference/specs/content-and-cache.md](../reference/specs/content-and-cache.md)。

## ADR-013：移除内部调试壳 `silex-cli`，收敛为 4-Crate Workspace

- **状态**：已采纳（取代 ADR-001 及 ADR-008 中保留 `silex-cli` 的部分）
- **决策**：彻底移除 `crates/silex-cli` 及仅为其服务的 `clap` 依赖与任务入口，Workspace 收敛为 `silex-core` / `silex-content` / `silex-skin` / `silex-app` 四个 crate。
- **依据**：核心库测试套件与桌面端已完备，继续维护独立 CLI 调试壳仅增加双轨同步与 CI 编译成本。
