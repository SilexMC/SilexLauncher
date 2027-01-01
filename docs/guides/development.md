# 本地开发、调试与发布指南

本指南面向首次上手与日常维护的开发者，集中说明环境依赖、常用命令、本地调试、测试组织与三平台打包流程。工程红线与完整门禁见 [../../AGENTS.md](../../AGENTS.md)。

## 1. 环境准备

- **Rust 工具链**：`rust-toolchain.toml` 跟踪浮动 `channel = "stable"`，`edition = "2024"`，因 `gpui-kit 1.0` 使用 `str::trim_prefix`，需保持 `rustc >= 1.100`（`rustup update stable`）。
- **推荐工具**：`just`（统一任务入口，见根目录 `justfile`）、`tombi`（TOML 格式化/校验）、`cargo-deny`（依赖合规审计）、`git-cliff`（变更日志生成）。
- **首次克隆启用 Git Hooks**：`just setup-hooks`（配置 `core.hooksPath .githooks`；`pre-commit` 除格式检查外，若已存在 `target/debug/xtask` 会自动毫秒级运行 `arch-check` 与 `doc-sync` 提醒，`commit-msg` 同时校验 Conventional Commits 与零 Emoji）。

### 平台构建依赖

- **Windows**：常规 Rust MSVC 工具链即可；Debug 构建下若未安装「图形工具」，D3D11 调试层仅会打印单次警告并自动回退。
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
| `just arch-check` / `just doc-sync` | 运行全量静态架构卫生门禁（含 `cliff.toml` 与 `release-plz.toml` 同步校验）/ 按 `docs/README.md` 触发器提示待同步文档 |
| `just gate` | 提交前全量串行门禁：`fmt-check` + `lint-toml` + `arch-check` + `clippy` + `test` + `deny` |
| `just build-release` | 构建 `silex-app` Release 二进制（启用 fat LTO、`opt-level = "s"`、`panic = "abort"`） |
| `just changelog-unreleased` | 预览未发布的 `git-cliff` 变更日志 |

> CI 智能分层与安全审计：`.github/workflows/ci.yml` 在 `pull_request` 与 `push` 到 `main` 均执行增量路径探测（仅在手动触发或基线提交不可用时回退全量），按工具级与 Crate 级精准调度 `lint-fast`（按需安装并运行 `rustfmt`、`tombi`、`cargo-deny`、`actionlint`）、`core-gate`（纯文档、发布配置或纯 `silex-app` 改动仅跑 `xtask arch-check`）、`app-windows`（仅改 `silex-app` 时只校验 `-p silex-app`，改动核心库或工程配置时跑全量 `--workspace`）与 `app-cross-check`（合入 `main`、手动触发或 PR 标记 `cross-platform` 时执行 Linux `cargo check -p silex-app`，当前暂缓 macOS runner），并在运行摘要页输出触发决策表；漏洞公告审计位于 `.github/workflows/audit.yml`（定时/手动），静态扫描位于 `.github/workflows/codeql.yml`。

## 3. 本地调试与环境变量

- **日志过滤**：基于 `tracing-subscriber` 的 `env-filter`，通过 `RUST_LOG` 控制输出级别（例如 `RUST_LOG=silex_core=debug,silex_app=info just run-app`）。
- **数据目录覆写**：设置 `SILEX_DATA_DIR` 可指定启动器根目录；否则遵循便携目录 `Silex` 或系统用户目录规则（见 `crates/silex-core/src/platform/config/paths/mod.rs`）。
- **微软 OAuth `client_id` 覆写**：支持通过 `SILEX_MS_CLIENT_ID` 覆写默认公开 ID。
- **核心引擎验证**：工作区已移除旧版内部调试 CLI，当前仅保留 `silex-app` 桌面宿主与核心库（`silex-core`、`silex-content`、`silex-skin`）测试回归。

## 4. 测试组织

项目严格执行生产与测试物理分离，生产 `.rs` 文件严禁内联 `#[cfg(test)] mod tests { ... }`：

- **`silex-core/tests/`**：`auth`、`config`、`instance`、`java`、`launch`、`loader`、`minecraft`、`net`（网络与协议大量使用 `wiremock`）。
- **`silex-content/tests/`**：单入口 `integration.rs` + `integration/{common,error,store,cache,modrinth,modpack,mcmod}`（共 79 条测试，零 `mod.rs`、零 `#[path]`）。
- **`silex-skin/tests/`**：单入口 `integration.rs` + `integration/{fixtures,texture,model,anim,raster,snapshot}`（零 `mod.rs`）。
- **`silex-app/tests/unit/`**：`i18n`、`app_helpers`、`state_v02`、`modrinth_ui`、`versions_tabs`、`export_and_settings`。

## 5. 发布与三平台打包

- 打包元数据位于 `packaging/linux/silex-launcher.desktop` 与 `packaging/macos/Info.plist.in`，自动发版 PR 配置位于 `release-plz.toml`（与 `cliff.toml` 的变更日志解析规则由 `xtask arch-check` 强制校验一致）。
- **自动化 Release PR（`.github/workflows/release-pr.yml`）**：合并业务代码到 `main` 时通过 `release-plz` 自动维护唯一的 Release PR（纯文档与 `.github/**` 改动通过 `paths-ignore` 降噪跳过；按 Conventional Commits 计算 SemVer，并同步更新 `Cargo.toml`、`Cargo.lock` 与 `CHANGELOG.md`）。
- **双平台构建与审批发布（`.github/workflows/release.yml`）**：合并 Release PR（或手动推送位于 `main` 历史上的 `v*` 标签）后自动触发（当前暂缓 macOS runner 构建，仅保留 Windows / Linux）：
  1. **秒级意图探测（`detect`）**：浅克隆并直接以 Python `tomllib` + `git ls-remote` 校验版本与远端标签；日常非发版合并到 `main` 时不安装 Rust 工具链，数秒跳过后续阶段。
  2. **门禁校验（`verify`）**：校验标签位于 `main` 历史中，并执行 `fmt`、`tombi`、`cargo-deny`、`cargo xtask arch-check` 与核心引擎 `clippy` / 单测。
  3. **双平台构建（`build` matrix）**：
     - **Windows**：`windows-latest` 构建 x64 Release 二进制（SignPath 签名步骤以注释预留）。
     - **Linux**：`ubuntu-22.04` 构建 x64 `.AppImage`（使用钉死版本与 SHA-256 校验的 `appimagetool 1.9.1`）。
  4. **产物组装（`package`）**：汇总双端产物、生成 `SHA256SUMS.txt` 与 `git-cliff` 发布说明并上传归档。
  5. **审批发布（`publish`）**：经 `release` 环境人工审批后按需打标、附加 GitHub SLSA Build Provenance 出处证明，并以幂等 `Draft -> Upload -> Publish` 流程对外发布。
