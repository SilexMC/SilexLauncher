# 本地开发、调试与发布指南

本指南面向首次上手与日常维护的开发者，集中说明环境依赖、常用命令、`silex-cli` 调试、测试组织与三平台打包流程。工程红线与完整门禁见 [../../AGENTS.md](../../AGENTS.md)。

## 1. 环境准备

- **Rust 工具链**：`rust-toolchain.toml` 跟踪浮动 `channel = "stable"`，`edition = "2024"`，因 `gpui-kit 1.0` 使用 `str::trim_prefix`，需保持 `rustc >= 1.100`（`rustup update stable`）。
- **推荐工具**：`just`（统一任务入口，见根目录 `justfile`）、`tombi`（TOML 格式化/校验）、`cargo-deny`（依赖合规审计）、`git-cliff`（变更日志生成）。
- **首次克隆启用 Git Hooks**：`just setup-hooks`（配置 `core.hooksPath .githooks`）。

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
| `just run-cli --help` | 运行内部调试壳（`silex-cli`，跳过 GPUI 编译） |
| `just check-core` / `just clippy-core` / `just test-core` | 快速校验 `silex-core`、`silex-content`、`silex-cli`（CI `core-gate` 另含 `-p silex-skin`） |
| `just gate` | 提交前全量串行门禁：`fmt-check` + `lint-toml` + `clippy` + `test` + `deny` |
| `just build-release` | 构建 `silex-app` Release 二进制（启用 fat LTO、`opt-level = "s"`、`panic = "abort"`） |
| `just changelog-unreleased` | 预览未发布的 `git-cliff` 变更日志 |

> CI 安全审计拆分：`.github/workflows/ci.yml` 的 `lint-fast` 仅执行 `cargo deny check licenses bans sources`；漏洞公告审计位于 `.github/workflows/audit.yml`（定时/手动），静态扫描位于 `.github/workflows/codeql.yml`。

## 3. 本地调试与环境变量

- **日志过滤**：基于 `tracing-subscriber` 的 `env-filter`，通过 `RUST_LOG` 控制输出级别（例如 `RUST_LOG=silex_core=debug,silex_app=info just run-app`）。
- **数据目录覆写**：设置 `SILEX_DATA_DIR` 可指定启动器根目录；否则遵循便携目录 `Silex` 或系统用户目录规则（见 `crates/silex-core/src/platform/config/paths/mod.rs`）。
- **微软 OAuth `client_id` 覆写**：支持通过 `SILEX_MS_CLIENT_ID` 覆写默认公开 ID（`silex-cli auth` 另支持 `--client-id`）。
- **`silex-cli` 核心子命令**（`crates/silex-cli/src/commands/mod.rs`）：
  - `info`：环境路径、默认配置、镜像路由与 `mc-authkit` 连通性诊断
  - `sanitize <text>`：`LogSanitizer` 脱敏验证
  - `auth`：离线 / 微软正版账号认证调试
  - `download`：原版清单查询与下载安装
  - `java`：本机 Java 运行时探测与版本匹配
  - `launch`：组装启动命令、准备 natives 并托管启动
  - `instance`：方案 A 独立实例 CRUD
  - `resource`：全局 CAS 资源库纳管、秒复制、外部导入与 GC
  - `modrinth`：Modrinth 社区检索、安装、更新与 `.mrpack` 导入导出
  - `loader`：Fabric / NeoForge / Forge / OptiFine 列表查询与安装

## 4. 测试组织

项目严格执行生产与测试物理分离，生产 `.rs` 文件严禁内联 `#[cfg(test)] mod tests { ... }`：

- **`silex-core/tests/`**：`auth`、`config`、`instance`、`java`、`launch`、`loader`、`minecraft`、`net`（网络与协议大量使用 `wiremock`）。
- **`silex-content/tests/`**：`smoke`、`store_blobs_and_link`、`store_metadata`、`store_index`、`store_manager`、`modrinth`、`modpack`。
- **`silex-skin/tests/`**：`skin_renderer.rs`。
- **`silex-app/tests/unit/`**：`i18n`、`app_helpers`、`state_v02`、`modrinth_ui`、`versions_tabs`、`export_and_settings`。

## 5. 发布与三平台打包

- 打包元数据位于 `packaging/linux/silex-launcher.desktop` 与 `packaging/macos/Info.plist.in`，自动发版 PR 配置位于 `release-plz.toml`（复用 `cliff.toml`）。
- **自动化 Release PR（`.github/workflows/release-pr.yml`）**：每次合并到 `main` 时通过 `release-plz` 自动维护唯一的 Release PR（按 Conventional Commits 计算 SemVer，并同步更新 `Cargo.toml`、`Cargo.lock` 与 `CHANGELOG.md`）。
- **三平台构建与审批发布（`.github/workflows/release.yml`）**：合并 Release PR（或手动推送位于 `main` 历史上的 `v*` 标签）后自动触发：
  1. **门禁校验（`verify`）**：通过 `cargo metadata` 解析版本、校验分支归属，并执行 `fmt`、`tombi`、`cargo-deny` 与核心引擎 `clippy` / 单测；日常非发版提交在数秒内自动跳过。
  2. **三平台构建（`build` matrix）**：
     - **Windows**：`windows-latest` 构建 x64 Release 二进制（SignPath 签名步骤以注释预留）。
     - **macOS**：`macos-15` 构建 arm64 `.app` 与压缩 `.dmg`（执行临时自签名 `codesign --sign -`）。
     - **Linux**：`ubuntu-22.04` 构建 x64 `.AppImage`（使用钉死版本与 SHA-256 校验的 `appimagetool 1.9.1`）。
  3. **产物组装（`package`）**：汇总三端产物、生成 `SHA256SUMS.txt` 与 `git-cliff` 发布说明并上传归档。
  4. **审批发布（`publish`）**：经 `release` 环境人工审批后按需打标、附加 GitHub SLSA Build Provenance 出处证明，并以幂等 `Draft -> Upload -> Publish` 流程对外发布。
