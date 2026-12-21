# 架构决策记录（ADR）

本文件以精炼条目沉淀 `SilexLauncher` 已拍板的核心技术决策与约束依据。

## ADR-001：3-Crate Workspace 分层（`silex-core` + `silex-app` + `silex-cli`）

- **状态**：已采纳
- **决策**：将核心引擎（`silex-core`）、桌面 UI（`silex-app`）与内部调试壳（`silex-cli`）拆分为 3 个 workspace 成员。
- **依据**：保持 `silex-core` 零 GPUI 依赖与全平台可编译，同时借助 `silex-cli` 在核心引擎开发期跳过 GPUI 编译链接，显著提升联调与回归效率。

## ADR-002：GPUI <-> Tokio 桥接采用方案 2A（极简内置封装）

- **状态**：已采纳
- **决策**：在 `silex-app/src/runtime.rs` 内自维护约 60–80 行 Zed 官方 `gpui_tokio` 同款桥接层，直接包裹多线程 Tokio Runtime 并提供 Drop 自动 `abort` 的 `spawn` 封装，不引入第三方 `gpui-tokio-bridge`。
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

## ADR-006：全中文仓内文档注释 + 简体中文提交信息 + `rust-i18n` v4 双语 UI

- **状态**：已采纳
- **决策**：仓内文档、注释与 Conventional Commits 全部采用简体中文并严禁 Emoji；UI 使用与 `gpui-kit` 同构的 `rust-i18n` v4，首批支持 `zh-CN` 与 `en-US`。
- **依据**：贴合中国社区定位，降低中文团队协作与维护阻力，同时为桌面端保留规范的多语言扩展能力。

## ADR-007：v0.1 桌面端视觉架构（现代双轨极简壳层 + 独立日志窗口）

- **状态**：已采纳
- **决策**：采用无边框自定义壳层、左侧 `62px` 可折叠图标导航栏、非主页 `224px` 浮岛二级菜单与暗色优先（深炭灰半透明表面层叠 + 天蓝主强调色 + 亮色/预设色板切换）的设计系统；首页采用居中单焦点启动区 + 左下实例快速切换浮岛 + 原地启动进度槽；实时脱敏日志在 v0.1 即通过 `gpui_kit::open_window` 以独立窗口落地，跨窗共享 `Entity<LogStore>`。详细规范见 [specs/ui-design.md](specs/ui-design.md)。
- **依据**：兼具高辨识度的现代极简视觉质感与国内玩家高频实用交互，且放弃实时高斯毛玻璃等高开销特效以保证 GPUI 跨平台流畅度；独立日志窗口配合 `gpui::list` `FollowMode::Tail` 满足多屏边玩边查日志与排障效率。
