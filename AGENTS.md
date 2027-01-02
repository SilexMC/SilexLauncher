# AGENTS.md

`SilexLauncher` 是纯 Rust + GPUI（经 `gpui-kit`）Minecraft 桌面启动器，认证协议消费 `mc-authkit`。本文件是 AI 协作的运行时路由与最高行为红线；完整命令见 `just --list`，动态文档索引与更新触发器以 [docs/README.md](docs/README.md) 为单一事实源。

## 不可逾越红线（最高优先级）

1. **语言与格式**：文档、注释（`///` / `//!` / `//`）与提交信息一律使用**简体中文**，**严禁 Emoji**；Rust 标识符保持英文。
2. **凭据与脱敏**：令牌仅存 OS Keyring，严禁将 `access_token` / `refresh_token` / `client_token` 明文写入配置或日志；Keyring 不可用时仅本次会话内存态运行并提示用户，严禁静默降级落盘。微软登录为 OAuth Public Client，仅由 `silex-app` 注入默认公开 `client_id`（支持 `SILEX_MS_CLIENT_ID` 覆写），严禁引入 `client_secret`。日志、子进程输出、命令预览与诊断导出必须经过 `LogSanitizer`。
3. **UI 文案隔离**：`silex-core` 严禁硬编码面向用户的自然语言提示，须返回强类型错误或结构化事件；`silex-app` 统一走 `rust-i18n`（7 语种一致性由 `just arch-check` 校验）。
4. **门禁与安全围栏**：严禁削弱编译器、Clippy（含 `let_underscore_must_use` / `await_holding_lock` / `await_holding_refcell_ref` / `struct_excessive_bools`）、`rustfmt`、`cargo-deny` 或 `xtask` 规则（含薄重导出壳禁令、`std::os::unix::fs::symlink` 白名单、`async` 同步阻塞 I/O 禁令、`silex-app` `std::fs` 白名单与 `.detach()` 棘轮预算）；生产源码严禁 `#[allow(...)]`，确需豁免须使用带理由的 `#[expect(..., reason = "...")]` 并经审阅。除 `silex-app/src/shell/tray_windows.rs` 外全仓禁止 `unsafe`。
5. **合规与 Git 边界**：严禁从 `../Cache/` 复制源码，严禁将 `../Debug/` 或真实凭据带入仓库，严禁在上级非 Git 目录 `SilexMC/` 执行 Git 操作。
6. **暂缓范围**：除非用户明确要求，否则不要主动实现 CurseForge 在线 API、崩溃诊断分析器、便携模式加密保险库或联机模块。

## 架构边界与写前必查

### Workspace 分层（依赖边界由 `xtask/src/rules.rs` 强制守护）

- `crates/silex-core`：纯 Rust 核心引擎（系统原语、下载/镜像、Java、配置/路径、账号编排、皮肤缓存、清单/Loader/实例、注入启动、脱敏、自更新）。禁 `gpui*`、`rusqlite`、`silex-content`、`silex-app`。
- `crates/silex-content`：纯 Rust 内容生态（CAS 硬链接资源库、SQLite 索引、Modrinth、mcmod、`.mrpack`）。仅单向依赖 `silex-core`，禁 `gpui*`、`silex-app`。
- `crates/silex-skin`：纯 Rust 3D 皮肤软光栅渲染引擎。零工作区依赖，禁 `gpui*` / `tokio*` / `reqwest` / `rusqlite`。
- `crates/silex-app`：GPUI 桌面宿主（仅经 `gpui-kit` 消费 GPUI，含 `TokioRuntime` 桥接）。禁直连 `rusqlite`、`mc-authkit`、`winreg`。
- `xtask`：基于 `syn` AST 的静态架构门禁工具（`publish = false`）。

### 写前 3 查（避免返工）

- **新增 `use` 前查内部 DAG**（权威规则见 `xtask/src/rules.rs`）：
  - `silex-app`：`shell -> features -> app -> ui -> infra`
  - `silex-app/features`：`{home, settings, downloads} -> {community, session, wardrobe} -> {accounts, instances}`
  - `silex-core`：`launch -> {loader -> instance -> minecraft, skin -> auth} -> config -> java -> net -> sys -> error`（`updater` 仅依赖 `config/net/sys/error`）
  - `silex-content`：`modpack -> {modrinth -> {store, cache}, store}`，`mcmod -> modrinth`（均依赖 `error`）
  - `silex-skin`：`snapshot -> raster -> {anim -> model, model} -> texture -> error`
- **建文件与写测试前查布局**：Rust `edition = "2024"`，全仓采用 `foo.rs + foo/`（零 `mod.rs`）；`crates/*/src/` 严禁内联 `#[cfg(test)] mod { ... }` 或 `*_tests.rs`，白盒单测放在 `crates/<crate>/tests/unit/`，源码内仅用单行 `#[cfg(test)] #[path = "..."] mod tests;` 挂载。
- **写通用基础设施前先复用**：原子写文件查 `sys/fs`、HTTP 请求查 `net/client`、日志脱敏查 `sys/sanitizer`、通用 UI 控件查 `ui/widgets`，禁止重造近义实现。

## 编码品味（工具查不出的约束）

- **借用先于克隆**：只读入参优先 `&str` / `&Path` / `&[T]`，跨异步或渲染边界共享大对象用 `Arc<T>` / `SharedString`，禁止为绕过借用检查随手 `.clone()`。
- **结构先于平铺**：函数参数超过 6 个，或结构体出现 3 个以上互斥布尔标志时，封装为参数结构体或状态枚举。
- **最小可见性与零尸骸**：重构直接删除旧路径，不留兼容壳或死代码；可见性按 `私有 -> pub(super) -> pub(crate) -> pub` 最小化，禁止仅为测试放宽可见性或扩张 `test_support`。
- **高内聚拆分**：按领域职责拆模块，禁止为凑 1000 行上限切出无语义的 `helpers_2.rs` / `part1.rs`；公开 API 补齐简体中文文档注释。

## 按需查阅与文档同步

**不要开局通读全部文档**，仅在任务触及对应域时读取：

| 任务涉及领域 | 按需读取入口 |
| --- | --- |
| 确认能力总览、模块边界或架构决策 | [docs/README.md](docs/README.md) / [docs/reference/architecture.md](docs/reference/architecture.md) / [docs/decisions/adr.md](docs/decisions/adr.md) |
| 账号、Keyring 或 `client_id` | [docs/reference/specs/auth-and-keyring.md](docs/reference/specs/auth-and-keyring.md) |
| 下载、镜像源或 Loader 安装 | [docs/reference/specs/download-and-mirrors.md](docs/reference/specs/download-and-mirrors.md) |
| 实例隔离、Java 探测、启动注入或脱敏 | [docs/reference/specs/launch-and-isolation.md](docs/reference/specs/launch-and-isolation.md) |
| CAS 硬链接库、缓存 v3、Modrinth / `.mrpack` | [docs/reference/specs/content-and-cache.md](docs/reference/specs/content-and-cache.md) |
| 3D 皮肤软光栅、盔甲纹饰或离线皮肤服务 | [docs/reference/specs/skin-and-wardrobe.md](docs/reference/specs/skin-and-wardrobe.md) |
| GPUI 视觉、布局壳层或多窗口 | [docs/reference/specs/ui-design.md](docs/reference/specs/ui-design.md) |
| 排查平台、GPUI 或协议疑难坑点 | [docs/guides/pitfalls.md](docs/guides/pitfalls.md) |

**同提交文档同步**：任何结构、能力或约束变更，必须在同一提交中对照 [docs/README.md](docs/README.md) 的触发器同步更新对应文档（可运行 `just doc-sync` 快速自查）；若变更门禁命令、语言策略或红线，同步更新本文件；若变更依赖或 `deny.toml`，确认 `cargo deny check` 通过。

## 验证分流与提交契约

| 改动范围 | 迭代期快速验证 | 提交前必跑门禁 |
| --- | --- | --- |
| 仅改 `docs/` 等纯文档 | 检查零 Emoji 与链接 | `just arch-check`（提交标题末尾加 `[skip ci]`） |
| 仅改 `core` / `content` / `skin` | `just clippy-core` + `just test-core` + `just arch-check` | `just gate` |
| 改动 `silex-app` / `xtask` / 工程配置 | `just arch-check` + 定向单测 | `just gate` |

- **离线回退**：`just gate` 中的 `cargo deny check` 需联网拉取漏洞库；离线环境改用 `cargo deny --offline check bans licenses sources`，并在回复中说明跳过联网审计。
- **原子化提交**：一次提交只承载一个清晰、可回滚的逻辑变更，提交前核对 `git status` 与 `git diff`，不混杂无关改动。
- **Commit Message**：简体中文 Conventional Commits，零 Emoji，标题面向 `CHANGELOG.md` 读者（例：`feat(core): 实现版本清单解析与镜像源自动回退`）。
