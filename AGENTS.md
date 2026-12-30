# AGENTS.md

本文件是 `SilexLauncher` 仓库的最高工程契约与 AI 协作入口。所有人类开发者与 AI 会话在修改本仓库前，必须先遵循本文件及 [docs/README.md](docs/README.md) 中的动态文档治理规范。

## 语言与格式红线

- **语言策略**：本仓库面向中国玩家与中文社区。所有仓库文档（`README.md`、`docs/`、`AGENTS.md`）、代码注释（`///`、`//!`、`//`）以及 Git Commit Message 统一使用**简体中文**；Rust 代码标识符、模块名、类型与错误枚举遵循英文惯例。
- **格式卫生**：代码、注释、文档与提交信息中**严禁使用任何 Emoji**（由 `just arch-check` 静态门禁强制校验）。
- **用户界面文案**：`silex-core` 严禁硬编码面向终端用户的自然语言提示，必须返回强类型错误或结构化事件；`silex-app` 统一通过 `rust-i18n`（v4）渲染本地化文案（内置 7 种语言：`zh-CN`、`zh-TW`、`en-US`、`ja-JP`、`ru-RU`、`es-ES`、`pt-BR`，键集与 `%{var}` 占位符一致性由 `just arch-check` 强制校验）。

## 项目架构与单向 DAG 拓扑

`SilexLauncher` 是 SilexMC 组织的 100% 纯 Rust Minecraft 桌面启动器，前端采用 GPUI + `gpui-kit`，后端采用纯 Rust，认证协议统一消费独立库 `mc-authkit`（crates.io `2.0.0`）。

### Cargo Workspace 分层

| Crate 路径 | 定位与职责 | 硬性依赖边界（`just arch-check` 强制守护） |
| --- | --- | --- |
| `crates/silex-core` | 纯 Rust 核心引擎（11 顶层扁平域 + `error`）：底层系统原语、多源下载与镜像策略、Java 探测与自动运行时、配置与方案 A 路径布局、账号编排与 `CredentialVault`、皮肤数据/预览缓存、版本清单/继承链/Loader、本地实例管理、`authlib-injector` 与离线皮肤服务注入、进程托管、日志脱敏与启动器自更新 | 禁 `gpui*`、`rusqlite`、`silex-content`、`silex-app`；`#![forbid(unsafe_code)]`；不硬编码 Azure `client_id` |
| `crates/silex-content` | 纯 Rust 内容生态引擎（5 域 + `error`）：XMCL 式全局内容寻址资源库（CAS）与硬链接引擎、SQLite 索引、社区图片/元数据缓存、mcmod 离线索引、Modrinth 社区检索与依赖安装、`.mrpack` 整合包导入导出 | 禁 `gpui*`、`silex-app`；`#![forbid(unsafe_code)]`；严格单向依赖 `silex-core` |
| `crates/silex-skin` | 纯 Rust 3D 皮肤软光栅渲染引擎（6 域）：Classic/Slim 骨骼模型、外层体素化、披风渲染、抗锯齿与离屏快照 | 禁 `gpui*`、`tokio*`、`reqwest`、`rusqlite` 与其余工作区 crate；`#![forbid(unsafe_code)]`；dev/release 均设 `opt-level = 3` |
| `crates/silex-app` | GPUI + `gpui-kit 1.0` 桌面宿主与 UI 层：窗口路由、衣柜/3D 视口、状态视图、主题、7 语言 i18n、`mimalloc` 全局分配器、`TokioRuntime` 桥接（方案 2A） | 禁直连 `rusqlite`、`mc-authkit`；仅 `shell/tray_windows.rs` 允许 `unsafe`；仅通过 `gpui-kit` 消费 GPUI |
| `xtask` | 跨平台静态架构与工程门禁工具（基于 `syn` AST + `toml`，`publish = false`） | 仅服务工程治理，不参与应用发布 |

### Crate 内部 DAG 速查（新增 `use` 前必核对，权威规则见 `xtask/src/rules.rs`）

- **`silex-app` 5 层**：`shell -> features -> app -> ui -> infra`
- **`silex-app/features` 3 层**：上层 `{home, settings, downloads}` -> 中层 `{community, session, wardrobe}` -> 底层 `{accounts, instances}`（底层出度为 0）
- **`silex-core` 11 域**：`launch -> {loader -> instance -> minecraft, skin -> auth} -> config -> java -> net -> sys -> error`（`updater` 独立依赖 `config/net/sys/error`）
- **`silex-skin` 6 域**：`snapshot -> raster -> {anim -> model, model} -> texture -> error`
- **`silex-content` 5 域**：`modpack -> {modrinth -> {store, cache}, store}`，`mcmod -> modrinth`（均依赖 `error`）

### 范围边界（当前版本 `1.5.0`）

- **已落地核心能力**：微软正版 / Yggdrasil（ALI） / 离线账号接入、OS Keyring v2 分代分片凭据存储、原版清单解析与多源 SHA1 并发下载（BMCLAPI + MCIM + 官方回退）、Java 自动探测与运行时自动下载（Adoptium / Zulu / Mojang）、方案 A 独立实例仓 + XMCL 式全局资源硬链接库（自动纳管、秒复制、外部 `.minecraft` 导入）、版本 `inheritsFrom` 继承链与四大 Mod Loader（Fabric / NeoForge / Forge / OptiFine）、Modrinth 5 类社区资源生态、`.mrpack` 导入导出、世界存档 NBT 解析与 QuickPlay、3D 皮肤渲染（`silex-skin` + 衣柜页 + 离线本地皮肤服务）、启动器手动检查与 GitHub Release 自更新、7 语言国际化、三平台发布打包配置。
- **后续演进（暂缓实现）**：CurseForge 在线 API、崩溃诊断分析器、便携模式加密保险库、联机模块。

## 工程、安全与反劣化红线

- **Rust 工具链与健壮性**：
  - 工具链基线：Rust `edition = "2024"`，稳定版要求 `>= 1.100`（见 `rust-toolchain.toml` 与 `docs/guides/pitfalls.md`）。
  - `silex-core`、`silex-content`、`silex-skin` 全 crate 强制 `#![forbid(unsafe_code)]`；`silex-app` 仅白名单文件 `shell/tray_windows.rs` 允许 `unsafe`。
  - Workspace 全局禁止 `unwrap()`、`expect()`、`panic!()`（`clippy::unwrap_used` / `expect_used` / `panic` 均为 `deny`；测试代码仅在明确测试目标内允许必要断言）。
  - 所有公开 API 必须补齐简体中文文档注释（`missing_docs = "warn"`）。
  - **目录与测试物理分离**：全仓采用 Rust 2024 `foo.rs + foo/` 风格（零 `mod.rs`）；`crates/*/src/` 严禁存放测试文件（`tests.rs` / `*_tests.rs`）或内联 `#[cfg(test)] mod ... { ... }` 代码块，白盒单元测试置于 `crates/<crate>/tests/unit/` 并通过单行 `#[cfg(test)] #[path = "..."] mod tests;` 挂载。
- **反 AI Slop 编码纪律**：
  - **借用先于克隆**：只读入参优先 `&str` / `&Path` / `&[T]`，跨异步或渲染边界共享大对象优先 `Arc<T>` / `SharedString`，禁止为绕过借用检查随手 `.clone()`。
  - **结构先于平铺**：函数入参超过 6 个或结构体出现 3 个以上互斥布尔标志时，封装为领域参数结构体或状态枚举。
  - **最小可见性与零尸骸**：重构直接替换并删除旧路径，禁止保留未使用的兼容壳、死代码或空壳转发；可见性按 `私有 -> pub(super) -> pub(crate) -> pub` 最小化，禁止仅为测试放宽生产可见性或扩张 `test_support`。
  - **复用先于重造**：新增文件原子写、HTTP 请求、日志脱敏、通用错误构造、UI 基础控件前，必须先检索 `sys/fs`、`net/client`、`sys/sanitizer`、`ui/widgets`，严禁复制近义实现。
  - **高内聚先于机械拆文件**：按领域职责自然切分模块，严禁为压行数机械切出无语义的 `helpers_2.rs` / `part1.rs`；单文件仅设 `<= 1000` 行防巨石安全阀（由 `just arch-check` 守护），函数复杂度与职责内聚才是首要标准。
  - **禁止绕过门禁**：未经用户同意，严禁削弱编译器、Clippy、`rustfmt`、`cargo-deny` 或 `xtask` 规则；生产源码严禁添加 `#[allow(...)]`（由 `just arch-check` 强制拦截），确需豁免须使用带理由的 `#[expect(..., reason = "...")]` 并经审阅。
- **凭据与日志安全**：
  - 严格仅使用 OS Keyring 保存令牌，严禁将任何 `access_token`、`refresh_token`、`client_token` 明文写入配置文件或日志；Keyring 不可用时仅允许本次会话内存态运行并明确提示用户，严禁静默降级为明文文件存储。
  - 微软正版登录属于 OAuth 2.0 Public Client，仅由 `silex-app` 注入官方默认公开 `client_id`（支持 `SILEX_MS_CLIENT_ID` 覆写），严禁引入任何 `client_secret`。
  - 启动器日志、游戏子进程输出、命令预览与诊断导出必须经过统一 `LogSanitizer` 脱敏管线。
- **合规红线**：严禁从上游参考仓（`../Cache/`）直接复制源码；所有借鉴须按本仓边界以地道 Rust 重新实现并遵守 MIT 协议。

## 动态文档与 AGENTS.md 同步协议

**代码即真理**：任何结构性代码变更，必须在同一提交中同步更新对应的动态文档，不允许留待后续补写。

### 变更触发映射表

| 代码或工程变更范围 | 必须同步更新的文档 |
| --- | --- |
| 新增/删除/拆分 crate、修改依赖边界、调整 `xtask/src/rules.rs` DAG 或 `TokioRuntime` 桥接 | `docs/reference/architecture.md`（若涉及边界或命令变化，同步更新 `AGENTS.md`） |
| 任意功能完成骨架、实现或通过测试 | `docs/status.md` |
| 新增或推翻重要技术选型与架构约束 | `docs/decisions/adr.md` |
| 修改账号编排、`CredentialVault`、`client_id` 策略 | `docs/reference/specs/auth-and-keyring.md` |
| 修改清单解析、`MirrorProvider`、下载校验或代理策略 | `docs/reference/specs/download-and-mirrors.md` |
| 修改版本隔离、Java 探测、`authlib-injector`、进程启动或 `LogSanitizer` | `docs/reference/specs/launch-and-isolation.md` |
| 修改视觉体系、布局壳层、多窗口契约或 UI 分层边界 | `docs/reference/specs/ui-design.md` |
| 踩到或解决非显而易见的平台、协议或 GPUI 坑点 | `docs/guides/pitfalls.md` |
| 变更验证门禁命令、语言策略、范围边界或工具链/工程配置基线 | `AGENTS.md` |
| 新增、升级依赖或调整 `deny.toml` | 运行 `cargo deny check` 确认许可证、来源与漏洞状态 |
| 准备发版 / 标记版本 Tag | 使用 `git cliff --tag vX.Y.Z -o CHANGELOG.md` 更新 `CHANGELOG.md` |

### AI 会话标准工作流

1. **读状态**：会话开始时按 `AGENTS.md` -> [docs/README.md](docs/README.md) -> [docs/status.md](docs/status.md) -> 目标规范文档的顺序快速定位上下文。
2. **小步实现**：优先在 `silex-core` / `silex-content` 跑通核心逻辑与测试，再接入 `silex-app` UI；新增跨模块 `use` 前先核对上方 DAG 速查表。
3. **跑门禁**：核心改动先跑 `just clippy-core`、`just test-core`、`just arch-check`；提交前必跑唯一完整门禁 `just gate`（已内含 `arch-check`）。
4. **同提交更新文档**：按上表刷新 `docs/` 及必要时的 `AGENTS.md`，再统一提交。

## 本地验证门禁命令

仓库通过根目录 `justfile`（执行 `just --list` 查看全部命令）与 `.cargo/config.toml` 双轨封装验证命令：

- **首次克隆启用 Git Hooks**：`just setup-hooks`（`git config core.hooksPath .githooks`）
- **格式与 TOML 检查**：`just fmt` / `just fmt-check` / `just lint-toml`
- **跨平台静态架构门禁（基于 `xtask` + `syn` AST，已接入 `just gate` 与 CI `core-gate`）**：
  - `just arch-check`（`cargo xtask arch-check`：4-Crate 依赖边界 + 5 套模块单向 DAG + 零 `mod.rs` + 零内联测试 + 零 `#[allow]` + `unsafe` 围栏 + 零 Emoji + 1000 行防巨石安全阀 + 7 语种 i18n 一致性）
  - 单项速查：`just check-dag` / `just check-i18n`
- **快速核心验证（跳过 GPUI 重编，与 CI `core-gate` 一致涵盖 `silex-core` + `silex-content` + `silex-skin`）**：
  - `just check-core` / `just clippy-core` / `just test-core`
- **全量 Workspace 门禁（提交前唯一必跑总入口）**：
  - `just gate`（一键串行执行 `fmt-check` + `lint-toml` + `arch-check` + `clippy` + `test` + `deny`）
  - 分步执行：`just clippy` / `just test` / `just deny`（离线核验：`cargo deny --offline check bans licenses sources`）
- **运行、构建与变更日志**：`just run-app` / `just build-release` / `just changelog-unreleased` / `just changelog`

## Git 与工作区纪律

- **仓库边界**：本仓库根目录为 `SilexLauncher/`，严禁在上级非 Git 目录 `SilexMC/` 执行任何 Git 操作，严禁将 `../Debug/` 或真实账号令牌提交进仓库。
- **原子化提交**：每次提交只承载一个清晰、独立、可回滚的逻辑变更，严禁将无关功能、重构、格式调整与工程配置混杂在同一提交中；提交前先核对 `git status` 与 `git diff`，按主题精准暂存分批提交。
- **提交信息规范与 `git-cliff`**：统一使用**简体中文 Conventional Commits**，零 Emoji。提交标题即未来 `CHANGELOG.md` 条目，须准确选用 `type(scope)` 并写出面向读者的清晰描述（示例：`feat(core): 实现版本清单解析与镜像源自动回退`、`fix(launch): 修复 Windows 控制台日志 GBK 编码乱码`）。
- **纯文档提交**：仅修改 Markdown 文档或非功能性配置时，在提交标题末尾附加 `[skip ci]`。
