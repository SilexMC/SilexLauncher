# 本地开发、调试与发布指南

本指南面向首次上手与日常维护的开发者，说明工具链依赖、常用任务、本地调试、测试组织与发布流程。工程红线与完整门禁见 [../../AGENTS.md](../../AGENTS.md)。

## 1. 环境准备

- **Rust 工具链**：`rust-toolchain.toml` 跟踪浮动 `channel = "stable"`，`edition = "2024"`，因 `gpui-kit` 使用 `str::trim_prefix`，需保持 `rustc >= 1.100`（`rustup update stable`）。
- **推荐工具**：`just`（统一任务入口，见根目录 [justfile](../../justfile)）、`tombi`（TOML 格式化/校验）、`cargo-deny`（依赖合规审计）、`git-cliff`（变更日志生成）。
- **首次克隆启用 Git Hooks**：`just setup-hooks`（配置 `core.hooksPath .githooks`；`pre-commit` 执行格式检查，若已存在 `target/debug/xtask` 还会自动运行 `arch-check` 与 `doc-sync` 提醒；`commit-msg` 校验 Conventional Commits 与零 Emoji）。

### 平台构建依赖

- **Windows**：常规 Rust MSVC 工具链即可；Debug 构建下若未安装「图形工具」，D3D11 调试层仅打印单次警告并自动回退。
- **macOS**：打包 `.dmg` 图标需要 `librsvg`（`rsvg-convert`）、系统自带 `sips`、`iconutil`、`codesign` 与 `hdiutil`。
- **Linux（Ubuntu 22.04 参考，来自 `.github/workflows/release.yml`）**：
  ```sh
  sudo apt-get install -y --no-install-recommends \
    pkg-config libasound2-dev libfontconfig1-dev libssl-dev \
    libvulkan-dev libwayland-dev libx11-dev libxcb1-dev \
    libxkbcommon-dev libxkbcommon-x11-dev libzstd-dev \
    librsvg2-bin desktop-file-utils file
  ```

## 2. 常用任务与 CI 对齐

| 命令 | 作用 |
| --- | --- |
| `just run-app` | Debug 模式启动桌面端（`silex-app`） |
| `just check-core` / `just clippy-core` / `just test-core` | 快速校验 `silex-core`、`silex-content`、`silex-skin`（跳过 GPUI 编译） |
| `just arch-check` / `just doc-sync` | 运行全量静态架构卫生门禁（含 DAG、i18n、发布配置同步与文档链接校验）/ 提示当前改动可能需要同步的工程文档 |
| `just gate` | 提交前全量串行门禁：`fmt-check` + `lint-toml` + `arch-check` + `clippy` + `test` + `deny` |
| `just build-release` | 构建 `silex-app` Release 二进制（启用 fat LTO、`opt-level = "s"`、`panic = "abort"`） |
| `just changelog-unreleased` | 预览未发布的 `git-cliff` 变更日志 |

> CI 分层与安全审计：`.github/workflows/ci.yml` 在 `pull_request` 与 `push` 到 `main` 执行增量路径探测，按工具级与 Crate 级精准调度 `lint-fast`、`core-gate`、`app-windows` 与 `app-cross-check`（Linux 交叉检查，当前暂缓 macOS runner）；定时/手动漏洞审计见 `.github/workflows/audit.yml`，静态扫描见 `.github/workflows/codeql.yml`。

## 3. 本地调试与环境变量

- **日志过滤**：基于 `tracing-subscriber` 的 `env-filter`，通过 `RUST_LOG` 控制级别（例如 `RUST_LOG=silex_core=debug,silex_app=info just run-app`）。
- **数据目录覆写**：设置 `SILEX_DATA_DIR` 可指定启动器根目录；否则按便携目录 `Silex` 或系统用户目录规则解析（见 `crates/silex-core/src/config/paths.rs`）。
- **微软 OAuth `client_id` 覆写**：支持通过 `SILEX_MS_CLIENT_ID` 覆写默认公开 ID。

## 4. 测试组织

全仓执行生产与测试物理分离，生产 `.rs` 文件严禁内联 `#[cfg(test)] mod tests { ... }`：

- **白盒单元测试**：统一置于 `crates/<crate>/tests/unit/`，仅在对应生产文件内用单行 `#[cfg(test)] #[path = "..."] mod tests;` 挂载。
- **黑盒集成测试**：各 crate 均收敛为唯一入口 `crates/<crate>/tests/integration.rs`，子模块按 `integration/<domain>.rs` 组织（零 `mod.rs`）；网络与协议测试大量使用 `wiremock`。
- **架构门禁自测**：`xtask/tests/integration.rs` 覆盖 AST 检查、DAG 边界、文档同步提醒、文档断链校验与提交信息校验。

## 5. 发布与多平台打包

- 打包元数据位于 `packaging/linux/silex-launcher.desktop` 与 `packaging/macos/Info.plist.in`，自动发版 PR 配置位于 `release-plz.toml`（与 `cliff.toml` 的规则一致性由 `xtask arch-check` 强制校验）。
- **自动化 Release PR（`.github/workflows/release-pr.yml`）**：合并业务代码到 `main` 时通过 `release-plz` 自动维护唯一 Release PR（纯文档与 `.github/**` 改动通过 `paths-ignore` 跳过；按 Conventional Commits 计算 SemVer 并同步更新 `Cargo.toml`、`Cargo.lock`、`CHANGELOG.md`）。
- **双平台构建与审批发布（`.github/workflows/release.yml`）**：合并 Release PR 或推送位于 `main` 历史上的 `v*` 标签后触发（Windows x64 同时产出 `.exe` 与 `.zip`，Linux x64 产出 `.AppImage`，暂缓 macOS runner；Windows 内置自更新器优先拉取 `.zip` 以节省弱网流量，无 `.zip` 时回退 `.exe`，Linux 仍优先 `.AppImage`）：
  1. `detect`：浅克隆并通过 Python 轻量解析与 `git ls-remote` 秒级判断是否发版；
  2. `verify`：校验标签在 `main` 历史中并执行 `fmt`、`tombi`、`cargo-deny`、`arch-check` 与核心引擎校验；
  3. `build`：Windows MSVC 构建（同时产出 `.exe` 与 Optimal 压缩的 `.zip`）与 Ubuntu 22.04 构建 `.AppImage`（钉死版本并校验 SHA-256 的 `appimagetool`）；
  4. `package`：汇总产物、生成 `SHA256SUMS.txt` 与 `git-cliff` 发布说明；
  5. `publish`：经 `release` 环境人工审批后打标、附加 GitHub SLSA Build Provenance 出处证明并执行幂等 `Draft -> Upload -> Publish`。
