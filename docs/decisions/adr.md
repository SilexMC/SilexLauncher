# 架构决策记录（ADR）

本文件以精炼条目沉淀 `SilexLauncher` 已拍板的核心技术决策与约束依据。

## ADR-001：3-Crate Workspace 分层（`silex-core` + `silex-app` + `silex-cli`）

- **状态**：已被 ADR-008 与 ADR-013 取代
- **决策**：将核心引擎（`silex-core`）、桌面 UI（`silex-app`）与内部调试壳（`silex-cli`）拆分为 3 个 workspace 成员。
- **依据**：保持 `silex-core` 零 GPUI 依赖与全平台可编译，同时借助 `silex-cli` 在核心引擎开发期跳过 GPUI 编译链接，显著提升联调与回归效率。

## ADR-002：GPUI <-> Tokio 桥接采用方案 2A（极简内置封装）

- **状态**：已采纳
- **决策**：在 `silex-app/src/runtime/mod.rs`（及 `throttle.rs`）内自维护约 60–80 行 Zed 官方 `gpui_tokio` 同款桥接层，直接包裹多线程 Tokio Runtime 并提供 Drop 自动 `abort` 的 `spawn` 封装，不引入第三方 `gpui-tokio-bridge`。
- **依据**：`gpui-kit 1.0.0` 锁定 `gpui = "=0.3.0"` 且无内置 Tokio 桥；现有社区桥接 crate 依赖旧版 `gpui 0.2.x` 存在类型冲突；`async-compat` 仅提供单线程运行时，无法满足 64 并发下载与子进程日志流吞吐需求。

## ADR-003：v0.1 凭据存储严格仅使用 OS Keyring

- **状态**：已采纳
- **决策**：所有敏感认证令牌（`access_token`、`refresh_token`、`client_token`）仅经由 `CredentialVault` 存入操作系统原生凭据库（Windows Credential Manager / macOS Keychain / Linux Secret Service）；严禁明文文件回退。
- **依据**：安全优先。极端无 Keyring 环境下仅提供“本次会话内存态有效”并提示用户；便携模式加密保险库（主密码 + Argon2id + AES-256-GCM）留待 v0.2+ 独立设计。

## ADR-004：Azure App `client_id` 由应用层注入，核心层零硬编码

- **状态**：已采纳
- **决策**：`silex-core` 要求调用方显式传入 `client_id`；`silex-app` 与 `silex-cli` 内置 SilexLauncher 官方默认公开 ID（`c7ed5fd1-6fc9-4702-a507-748d25bb1e8b`），并支持编译期 `SILEX_MS_CLIENT_ID` 及运行期覆写；严禁引入 `client_secret`。
- **依据**：桌面端属于 OAuth 2.0 Public Client，公开 `client_id` 非机密；同时保留社区 Fork 与测试环境无痛替换能力。

## ADR-005：国内玩家刚需内置于核心引擎（默认隔离 + BMCLAPI 自动回退 + 脱敏）

- **状态**：已采纳
- **决策**：`silex-core` 原生内置默认版本隔离（三级策略）、`MirrorProvider` 域级镜像路由（BMCLAPI 优先 + 官方源兜底）、`authlib-injector` 自动注入与 `LogSanitizer` 统一脱敏管线。
- **依据**：覆盖国内玩家最核心的下载可用性、多版本兼容、外置登录与社区求助防泄密痛点。

## ADR-006：全中文仓内文档注释 + 简体中文提交信息 + `rust-i18n` v4 多语言 UI

- **状态**：已采纳（已由首批双语扩展至 7 语言）
- **决策**：仓内文档、注释与 Conventional Commits 全部采用简体中文并严禁 Emoji；UI 使用与 `gpui-kit` 同构的 `rust-i18n` v4，当前内置 `zh-CN`、`zh-TW`、`en-US`、`ja-JP`、`ru-RU`、`es-ES`、`pt-BR` 7 种语言。
- **依据**：贴合中国社区定位，降低中文团队协作与维护阻力，同时为桌面端保留规范的多语言扩展能力。

## ADR-007：v0.1 桌面端原创视觉架构（“燧石极简”顶栏胶囊 + 非对称启动台 + 独立日志窗口）

- **状态**：已采纳
- **决策**：采用 100% 原创的“燧石极简（Flint & Slate）”设计体系——顶部 `56px` 一体化胶囊标题导航栏、深黑曜石板岩暗色优先基底（`#0F1117`/`#13161F`）配燧石青碧（`#14B8A6`）招牌强调色与亮色/8 色板热切换；首页采用左 62% 主启动舞台大卡 + 右 38% 实例切卡栈的非对称双栏启动台；子页采用水平分段子标签与双列 Bento 卡片网格；实时脱敏日志在 v0.1 通过 `gpui_kit::open_window` 以独立窗口落地，跨窗共享 `Entity<LogStore>`。详细规范见 [../reference/specs/ui-design.md](../reference/specs/ui-design.md)。
- **依据**：彻底区别于既有第三方启动器的视觉轮廓，形成 SilexLauncher 独立高辨识度品牌形象，同时放弃实时毛玻璃等高开销特效以保证 GPUI 1:1 还原与跨平台流畅度。

## ADR-008：v0.2+ 5-Crate 分层、方案 A 独立实例仓与 XMCL 式全局资源链接库

- **状态**：部分被 ADR-013 取代（自移除 `silex-cli` 后收敛为 4-Crate DAG；方案 A 独立实例仓与全局资源链接库保持不变）
- **决策**：
  1. **Workspace 升级为 5-Crate 单向 DAG**：`mc-authkit <- silex-core <- silex-content <- silex-app`，`silex-skin` 作为纯 Rust 零 `unsafe` 渲染库由 `silex-core` 与 `silex-app` 共同依赖（`silex-cli` 依赖 `silex-core` + `silex-content`）。
  2. **`silex-core` 顶层 5 域收拢（零 SQLite、零 UI）**：收拢为 `platform/{config,net,java,fs,memory,updater}`、`auth/`、`game/{minecraft,loader,launch}`、`instance/`、`skin/`；`silex-content` 承载 `store/`（CAS + 硬链接 + SQLite）、`cache/`、`mcmod/`、`modrinth/` 与 `modpack/`。
  3. **方案 A 同盘统一根目录布局**：默认将 `shared/{assets,libraries,versions,runtimes}`、`resources/{blobs,index.db}`、`instances/<instance_id>/` 收敛在同一 `<silex_root>` 下，彻底移除全局不隔离模式（读取旧版 `config.toml` 时容错忽略 `isolation` 字段并平滑升级）；同盘优先使用 NTFS 硬链接（跨卷降级复制），`blobs/` 只读保护防污染，用户手动拖入模组/资源包/光影包时自动纳管去重，外部 `.minecraft`/PCL/HMCL 资产通过「导入外部实例」迁移。
- **依据**：防止 `silex-core` 因引入 SQLite、Modrinth 与整合包逻辑而膨胀，同时通过天然同盘布局确保 Windows 免管理员权限 100% 命中硬链接零双倍磁盘占用，兼顾多实例彻底隔离与跨实例秒复用体验。

## ADR-009：纯 Rust CPU 软光栅 3D 皮肤引擎（`silex-skin`）与离线本地皮肤服务

- **状态**：已采纳
- **决策**：新增独立 crate `crates/silex-skin`（`#![forbid(unsafe_code)]`，零 GPUI/异步依赖），并在根 `Cargo.toml` 的 `[profile.dev]` 与 `[profile.release]` 下单独配置 `opt-level = 3`；离线账号的本地皮肤绑定经由 `silex-core/src/game/launch/offline_skin.rs` 启动本地回环 `127.0.0.1:0` Yggdrasil 服务并配合 `authlib-injector` 注入游戏。
- **依据**：避免引入重型 3D GPU 管线与平台着色器兼容问题，确保衣柜实时预览帧率与离线账号皮肤渲染一致性。

## ADR-010：`silex-app` 采用 `mimalloc` 全局分配器

- **状态**：已采纳
- **决策**：`crates/silex-app/src/main.rs` 显式启用 `mimalloc::MiMalloc` 作为 `#[global_allocator]`。
- **依据**：降低 GPUI 高频 UI 分配、图片解码与软光栅帧缓冲场景下的分配器开销。

## ADR-011：内置 GitHub Release 自更新与托管 Java 运行时下载

- **状态**：已采纳
- **决策**：`silex-core/src/platform/updater/` 实现基于 GitHub Releases 的版本检查、下载、SHA-256 校验与替换安装（启动时执行 `cleanup_old_binary()` 清理旧二进制）；`silex-core/src/platform/java/runtime/` 支持从 Adoptium / Zulu / Mojang 下载 Java 运行时至 `shared/runtimes/`。
- **依据**：减少用户在安装对应版本 Java 与跟进启动器版本时的手动操作成本。

## ADR-012：远程资源缓存 v3 智能化重构（透明 Deflate 压缩、分类滞后治理与悬停零写盘热槽）

- **状态**：已采纳
- **决策**：
  1. **零新增第三方 Crate 复用 `flate2`**：`RemoteCache` 升级至 Schema v3（迁移时自动清理膨胀的旧版 `modrinth:versions` 并执行 `VACUUM`），对 `>= 1024B` 载荷采用自适应 Raw Deflate 透明压缩（不可压缩自动回退明文，读取损坏自动删除自愈），全程复用既有 `flate2` 依赖，不引入额外压缩 Crate。
  2. **不提供模组更新日志（changelog）展示**：Modrinth 版本拉取与落盘链路统一请求 `include_changelog=false` 并在写盘前防御性剥离 `changelog`，彻底消除版本列表 JSON 的主体存储膨胀。
  3. **分类隔离 + 100%/85% 滞后水位 + 价值感知淘汰**：为 `modrinth:project` / `modrinth:versions` / `modrinth:search` / `loader:list` / `modrinth:hash_miss` 设定独立字节与条数配额及硬 TTL，单条压缩后超过 2 MiB 拒收并删除同键旧值，淘汰按价值分与 `pinned` 已安装项目保活排序。
  4. **WAL 读写连接分离与内存合并 Touch**：文件模式分离只读（`query_only = ON`）与写连接，读命中不再同步写盘更新 `last_accessed_at` / `hit_count`，改由内存哈希表合并后在写操作、淘汰、显式刷盘或 Drop 时批量落盘；`ImageCache` 补齐 HTTP 304 复用闭环。
  5. **悬停零写盘内存热槽与应用层多级缓存**：社区列表悬停预取采用 250ms 防抖与有界短期内存热槽，绝不直接写入 SQLite，仅在用户实际点击进入详情消费热槽后才单事务落盘；叠加进程内 L1 热缓存、详情单飞去重、离线 Stale-If-Error 降级、哈希负缓存（`modrinth:hash_miss`）与按实际 `db + wal + shm + images` 统计的诚实磁盘占用。
- **依据**：在零新增依赖前提下同时解决 `remote_cache.db` 体积膨胀、高频读触发 SQLite 写锁竞争、列表悬停无效写放大与离线弱网体验退化问题，使社区浏览与实例资源管理在长期使用下保持稳定低占用与低延迟。

## ADR-013：移除内部调试壳 `silex-cli`，收敛为 4-Crate Workspace

- **状态**：已采纳（取代 ADR-001 及 ADR-008 中保留 `silex-cli` 的部分）
- **决策**：彻底移除 `crates/silex-cli` 及仅为其服务的 `clap` 依赖、`run-cli` 别名与任务入口，Workspace 收敛为 `silex-core` / `silex-content` / `silex-skin` / `silex-app` 四个 crate。
- **依据**：核心引擎与内容生态现已具备完善的单元与集成测试套件，桌面端 `silex-app` 已完整接入全部功能；继续维护独立 CLI 调试壳仅增加双轨同步与 CI 编译成本。
