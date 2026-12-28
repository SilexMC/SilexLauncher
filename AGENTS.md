# AGENTS.md

本文件是 `SilexLauncher` 仓库的最高工程契约与 AI 协作入口。所有人类开发者与 AI 会话在修改本仓库前，必须先遵循本文件及 [docs/README.md](docs/README.md) 中的动态文档治理规范。

## 语言与格式红线

- **语言策略**：本仓库面向中国玩家与中文社区。所有仓库文档（`README.md`、`docs/`、`AGENTS.md`）、代码注释（`///`、`//!`、`//`）以及 Git Commit Message 统一使用**简体中文**；Rust 代码标识符、模块名、类型与错误枚举遵循英文惯例。
- **格式卫生**：代码、注释、文档与提交信息中**严禁使用任何 Emoji**。
- **用户界面文案**：`silex-core` 严禁硬编码面向终端用户的自然语言提示，必须返回强类型错误或结构化事件；`silex-app` 统一通过 `rust-i18n`（v4）渲染本地化文案（内置 7 种语言：`zh-CN`、`zh-TW`、`en-US`、`ja-JP`、`ru-RU`、`es-ES`、`pt-BR`）。

## 项目架构与当前阶段

`SilexLauncher` 是 SilexMC 组织的 100% 纯 Rust Minecraft 桌面启动器，前端采用 GPUI + `gpui-kit`，后端采用纯 Rust，认证协议统一消费独立库 `mc-authkit`（crates.io `2.0.0`）。

### Cargo Workspace 分层

| Crate 路径 | 定位与职责 | 硬性依赖边界 |
| --- | --- | --- |
| `crates/silex-core` | 纯 Rust 核心引擎（5 域：`platform` / `auth` / `game` / `instance` / `skin`）：配置与方案 A 路径布局、账号编排与 `CredentialVault`、版本清单/继承链/Loader 与多源下载校验、Java 探测与自动运行时下载、`authlib-injector` 与离线皮肤服务注入、进程托管、日志脱敏、启动器自更新、皮肤数据/预览缓存与本地实例管理 | **零 GPUI 依赖、零 SQLite 依赖**；`#![forbid(unsafe_code)]`；不硬编码 Azure `client_id` |
| `crates/silex-content` | 纯 Rust 内容生态引擎（5 域：`store` / `cache` / `mcmod` / `modrinth` / `modpack`）：XMCL 式全局内容寻址资源库（CAS）与硬链接引擎、SQLite 索引、社区图片/元数据缓存、mcmod 辅助、Modrinth 社区检索与依赖安装、`.mrpack` 整合包导入导出 | **零 GPUI 依赖**；`#![forbid(unsafe_code)]`；严格单向依赖 `silex-core` |
| `crates/silex-skin` | 纯 Rust 3D 皮肤软光栅渲染引擎（`anim` / `model` / `raster` / `snapshot` / `texture` / `voxel`）：Classic/Slim 骨骼模型、外层体素化、披风渲染、抗锯齿与离屏快照 | **零 GPUI 依赖、零异步依赖**；`#![forbid(unsafe_code)]`；dev/release 单独配置 `opt-level = 3` |
| `crates/silex-app` | GPUI + `gpui-kit 1.0` 桌面宿主与 UI 层：窗口路由、衣柜/3D 视口、状态视图、主题、7 语言 i18n、`mimalloc` 全局分配器、`TokioRuntime` 桥接（方案 2A） | 仅通过 `gpui-kit` 消费 GPUI，不引入不兼容的第三方桥接 crate |
| `crates/silex-cli` | 极薄内部调试壳：用于跳过 GPUI 编译快速联调与回归 `silex-core` / `silex-content` 端到端流程 | 仅依赖 `silex-core`、`silex-content` 与轻量 CLI 工具，不承载核心业务逻辑 |

### 范围边界（当前版本 `1.2.0`）

- **已落地核心能力**：微软正版 / Yggdrasil（ALI） / 离线账号接入、OS Keyring v2 分代分片凭据存储、原版清单解析与多源 SHA1 并发下载（BMCLAPI + MCIM + 官方回退）、Java 自动探测与运行时自动下载（Adoptium / Zulu / Mojang）、方案 A 独立实例仓 + XMCL 式全局资源硬链接库（自动纳管、秒复制、外部 `.minecraft` 导入）、版本 `inheritsFrom` 继承链与四大 Mod Loader（Fabric / NeoForge / Forge / OptiFine）、Modrinth 5 类社区资源生态、`.mrpack` 导入导出、世界存档 NBT 解析与 QuickPlay、3D 皮肤渲染（`silex-skin` + 衣柜页 + 离线本地皮肤服务）、启动器手动检查与 GitHub Release 自更新、7 语言国际化、三平台发布打包配置。
- **后续演进（暂缓实现）**：CurseForge 在线 API、崩溃诊断分析器、便携模式加密保险库、联机模块。

## 工程与安全红线

- **Rust 内存与健壮性**：
  - 工具链基线：Rust `edition = "2024"`，因 `gpui-kit 1.0` 使用 `str::trim_prefix`，稳定版工具链要求 `>= 1.100`（见 `rust-toolchain.toml` 与 `docs/guides/pitfalls.md`）。
  - `silex-core` 与 `silex-content` 全 crate 强制 `#![forbid(unsafe_code)]`。
  - Workspace 全局禁止 `unwrap()`、`expect()`、`panic!()`（`clippy::unwrap_used` / `expect_used` / `panic` 均为 `deny`；测试代码仅在明确测试目标内允许必要断言）。
  - 所有公开 API 必须补齐简体中文文档注释（`missing_docs = "warn"`）。
  - 单文件保持职责单一、精炼可读（软警戒 280 行，硬红线 400 行，按文件总行数统计）。
  - **生产与测试物理分离**：`crates/*/src/` 严禁存放测试代码（既严禁内联 `#[cfg(test)] mod tests { ... }` 代码块，也严禁放置 `tests.rs` / `*_tests.rs` 测试文件）；公开 API 测试与需访问私有项的单元测试统一置于 `crates/<crate>/tests/`，私有项单元测试在生产文件至多保留 `#[cfg(test)] #[path = "..."] mod tests;` 声明。
- **凭据与日志安全**：
  - 当前阶段（v0.1 / v0.2）**严格仅使用 OS Keyring**（Windows 凭据管理器 / macOS Keychain / Linux Secret Service）保存令牌，严禁将任何 `access_token`、`refresh_token`、`client_token` 明文写入配置文件或日志。
  - 若运行环境 Keyring 不可用，仅允许本次会话内存态运行并明确提示用户，严禁静默降级为明文文件存储。
  - 微软正版登录属于 OAuth 2.0 Public Client，仅由 `silex-app` / `silex-cli` 注入官方默认公开 `client_id`（支持 `SILEX_MS_CLIENT_ID` 覆写），严禁引入任何 `client_secret`。
  - 启动器日志、游戏子进程输出、命令预览与诊断导出必须经过统一 `LogSanitizer` 脱敏管线。
- **工程配置与治理纪律**：
  - 未经用户同意，严禁削弱、关闭或绕过编译器、Clippy、`rustfmt` 或 `cargo-deny` 规则（严禁盲目 `ignore` 真实安全漏洞）。
  - 根目录工程配置分工明确：`rustfmt.toml` 仅允许 stable 选项；`tombi.toml` 负责 TOML 格式化与 Schema 校验；`.cargo/config.toml` 仅放跨平台安全别名与网络配置（禁止硬编码单机链接器）；`deny.toml` 负责许可证、来源与安全漏洞审计；`cliff.toml`、`release-plz.toml` 与 `CHANGELOG.md` 负责基于提交历史自动维护 Release PR 与变更日志；`justfile` 统一收束全工作区常用任务入口；`.githooks/` 提供 `pre-commit` 与 `commit-msg` 本地钩子。
  - 严禁从上游参考仓（`../Cache/`）直接复制源码；所有借鉴须按本仓边界以地道 Rust 重新实现并遵守 MIT 协议。

## 动态文档与 AGENTS.md 同步协议

**代码即真理**：任何结构性代码变更，必须在同一提交中同步更新对应的动态文档，不允许留待后续补写。

### 变更触发映射表

| 代码或工程变更范围 | 必须同步更新的文档 |
| --- | --- |
| 新增/删除/拆分 crate、修改依赖边界、调整 `TokioRuntime` 桥接 | `docs/reference/architecture.md`（若涉及边界或命令变化，同步更新 `AGENTS.md`） |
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
2. **小步实现**：优先在 `silex-core` + `silex-cli` 跑通核心逻辑与单测，再接入 `silex-app` UI。
3. **跑门禁**：完成代码后执行下方验证命令，确保零警告、全测试通过。
4. **同提交更新文档**：按上表刷新 `docs/`（尤其是 `docs/status.md`）及必要时的 `AGENTS.md`，再统一提交。

## 本地验证门禁命令

仓库通过根目录 `justfile`（统一任务入口，执行 `just --list` 查看全部命令）与 `.cargo/config.toml`（底层 Cargo 别名）双轨封装验证命令。安装 `just` 后优先使用 `just <recipe>`，未安装时可直接执行对应底层命令：

- **首次克隆启用 Git Hooks**：
  - `just setup-hooks`（等价于 `git config core.hooksPath .githooks`）
- **格式与 TOML 规范检查**：
  - `just fmt`（自动格式化 Rust + TOML） / `just fmt-check`（等价于 `cargo fmt-check` + `tombi format --check`）
  - `just lint-toml`（等价于 `tombi lint`）
- **快速核心验证（跳过 GPUI 重编）**：
  - `just check-core`（等价于 `cargo check-core`）
  - `just clippy-core`（等价于 `cargo clippy -q -p silex-core -p silex-content -p silex-cli --all-targets -- -D warnings`；注：CI `core-gate` 额外包含 `-p silex-skin`）
  - `just test-core`（等价于 `cargo test -q -p silex-core -p silex-content -p silex-cli`；注：CI `core-gate` 额外包含 `-p silex-skin`）
- **全量 Workspace 门禁（提交前必跑）**：
  - `just gate`（一键串行执行 `fmt-check` + `lint-toml` + `clippy` + `test` + `deny`）
  - 分步执行：`just clippy`（`cargo clippy-all`）、`just test`（`cargo test-all`）、`just deny`（`cargo deny check`；离线快速核验：`cargo deny --offline check bans licenses sources`）。注：CI `ci.yml` 的 `lint-fast` 仅执行 `licenses bans sources`，安全公告审计已拆分至独立定时/手动工作流 `.github/workflows/audit.yml`，静态安全扫描由 `.github/workflows/codeql.yml` 执行。
- **常用运行与发版构建**：
  - `just run-app`（`cargo run-app`） / `just run-cli --help`（`cargo run-cli -- --help`） / `just build-release`
- **变更日志生成（发版前必跑，需安装 `git-cliff`）**：
  - `just changelog-unreleased`（`git cliff --unreleased`） / `just changelog`（`git cliff -o CHANGELOG.md`）；发版打标时运行 `git cliff --tag vX.Y.Z -o CHANGELOG.md`
- **防腐静态门禁（提交前必跑：src 零内联测试块 + src 零测试文件 + 生产文件总行数 <= 400 + 任意 src/tests 目录平铺 <= 8 个 .rs 文件）**：
  - PowerShell：`Get-ChildItem -Recurse -Filter *.rs crates/*/src | ForEach-Object { if ($_.Name -eq 'tests.rs' -or $_.Name -like '*_tests.rs') { throw "Test file in src gate failed: $($_.FullName)" }; $c = Get-Content $_.FullName; $r = Get-Content $_.FullName -Raw; if ($c.Count -gt 400 -or ($r -match '(?s)#\[cfg\(test\)\]\s*mod\s+tests\s*\{')) { throw "Anti-decay gate failed: $($_.FullName) ($($c.Count) lines)" } }; Get-ChildItem -Directory -Recurse crates/*/src, crates/*/tests | ForEach-Object { $n = (Get-ChildItem -File -Filter *.rs $_.FullName).Count; if ($n -gt 8) { throw "Directory fan-out gate failed: $($_.FullName) ($n files)" } }`

## Git 与工作区纪律

- **仓库边界**：本仓库根目录为 `SilexLauncher/`，严禁在上级非 Git 目录 `SilexMC/` 执行任何 Git 操作，严禁将 `../Debug/` 或真实账号令牌提交进仓库。
- **原子化提交**：每次提交只承载一个清晰、独立、可回滚的逻辑变更，严禁将无关功能、重构、格式调整与工程配置混杂在同一提交中；提交前先核对 `git status` 与 `git diff`，按主题精准暂存分批提交。
- **提交信息规范与善用 `git-cliff`**：统一使用**简体中文 Conventional Commits**，零 Emoji。本仓已接入 `git-cliff`（`cliff.toml`）直接按提交历史生成 `CHANGELOG.md`，提交标题即未来变更日志条目，须准确选用 `type(scope)` 并写出面向读者的清晰描述；日常可用 `git cliff --unreleased` 审阅未发布变更，里程碑收口或发版时用 `git cliff -o CHANGELOG.md` / `git cliff --tag vX.Y.Z -o CHANGELOG.md` 自动更新日志，避免手写流水账。示例：
  - `feat(core): 实现版本清单解析与镜像源自动回退`
  - `feat(app): 接入账号管理页与双语切换`
  - `fix(launch): 修复 Windows 控制台日志 GBK 编码乱码`
  - `docs: 同步 v0.1 下载引擎实现状态 [skip ci]`
- **纯文档提交**：仅修改 Markdown 文档或非功能性配置时，在提交标题末尾附加 `[skip ci]`。
