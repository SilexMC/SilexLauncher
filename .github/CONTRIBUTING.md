# 贡献指南

> [English Version](#english-version)
>
> 本页作为贡献快速入口。完整架构设计、工程契约与开发文档请查阅 [AGENTS.md](../AGENTS.md) 与 [docs/README.md](../docs/README.md)。

## 欢迎 AI 智能体贡献

本项目**欢迎高质量的 AI 辅助开发与编程智能体贡献**（包括缺陷修复、功能实现、测试补全、性能优化与文档完善），拒绝未经验证的自动化灌水 PR。

- **强制前置阅读**：无论你是人类开发者还是 AI 智能体，在修改任何代码前，**必须先完整阅读仓库根目录的 [AGENTS.md](../AGENTS.md)**，并严格遵守其中的架构分层、安全红线、文档同步协议与提交流程。
- **质量标准一视同仁**：所有 AI 生成的改动必须经过充分理解与本地验证，通过全部门禁检查，并在同一提交中同步更新对应的 `docs/` 文档。

## 开始之前

1. 阅读 [AGENTS.md](../AGENTS.md)（工程红线、Crate 依赖边界与同步协议）和 [docs/README.md](../docs/README.md)（文档路由）。
2. 安装 Rust `stable` 工具链（仓库根目录 [rust-toolchain.toml](../rust-toolchain.toml) 已锁定 `rustfmt`、`clippy` 与 `rust-src` 组件）。
3. 启用本地 Git Hooks（自动校验格式与 Conventional Commits）：

```powershell
# 已安装 just 时推荐
just setup-hooks

# 或直接通过 Git 启用
git config core.hooksPath .githooks
```

## 提交前门禁

根目录 [justfile](../justfile) 已收束全部常用命令（运行 `just --list` 查看完整列表）：

```powershell
# 一键全量门禁（fmt-check + lint-toml + clippy + test + deny）
just gate

# 未安装 just 时可直接运行底层命令
cargo fmt-check
tombi format --check
tombi lint
cargo clippy-all
cargo test-all
cargo deny check
```

只改核心引擎且不想重编 GPUI 时，可优先运行 `just clippy-core` / `just test-core`，或用 `just run-cli info` 快速联调。

## PR 与提交规范

- 通过功能分支 → Pull Request → 审查后以 Squash Merge 合入 `main`。
- 提交信息遵循 **简体中文 Conventional Commits**（`type(scope): 描述`，如 `feat(app): ...`、`fix(core): ...`、`docs: ... [skip ci]`），严禁使用 Emoji；本地 `commit-msg` hook 会自动校验格式。
- PR 模板位于 [.github/PULL_REQUEST_TEMPLATE/](./PULL_REQUEST_TEMPLATE/)（`feature.md`、`bug_fix.md`、`docs.md`、`dependencies.md`、`refactor_perf.md`、`release.md`），可通过 `gh pr create --template <文件名>` 或 compare URL 的 `?template=` 指定。

## 安全与许可证

- 本项目基于 [MIT License](../LICENSE) 开源；新增依赖请优先选用 MIT / Apache-2.0 等兼容宽松许可，并通过 `cargo deny check` 审计。
- 严禁提交真实账号令牌、密码、个人绝对路径或未脱敏的启动日志。
- 参与即同意 [行为准则](./CODE_OF_CONDUCT.md)；安全漏洞请按 [安全政策](./SECURITY.md) 私密上报。

---

<a id="english-version"></a>

# Contributing Guide

> This page serves as a quick entry point. For the full architecture, engineering contract, and living documentation, see [AGENTS.md](../AGENTS.md) and [docs/README.md](../docs/README.md).

## AI Agent Contributions Welcome

This project **welcomes high-quality AI-assisted and coding agent contributions** (including bug fixes, feature implementations, test coverage, performance improvements, and documentation), while rejecting unverified automated slop PRs.

- **Mandatory Reading**: Whether you are a human developer or an AI agent, you **must read [AGENTS.md](../AGENTS.md) in full before modifying any code**, and strictly follow its crate boundaries, security rules, documentation sync protocol, and commit conventions.
- **Equal Quality Bar**: All AI-authored changes must be thoroughly understood and locally verified, pass every quality gate, and update the corresponding `docs/` files in the same commit.

## Before You Start

1. Read [AGENTS.md](../AGENTS.md) (engineering rules, crate boundaries, and sync protocol) and [docs/README.md](../docs/README.md) (documentation index).
2. Install the Rust `stable` toolchain (the root [rust-toolchain.toml](../rust-toolchain.toml) pins `rustfmt`, `clippy`, and `rust-src`).
3. Enable local Git Hooks (fast format checks and Conventional Commits validation):

```powershell
# Recommended if `just` is installed
just setup-hooks

# Or configure Git directly
git config core.hooksPath .githooks
```

## Pre-Submission Gate

The root [justfile](../justfile) consolidates all workspace commands (run `just --list` for the full list):

```powershell
# Run the full local gate (fmt-check + lint-toml + clippy + test + deny)
just gate

# Or run the underlying commands directly if `just` is not installed
cargo fmt-check
tombi format --check
tombi lint
cargo clippy-all
cargo test-all
cargo deny check
```

When iterating only on the core engine without recompiling GPUI, run `just clippy-core`, `just test-core`, or `just run-cli info`.

## Pull Requests & Commit Conventions

- Open a Pull Request from a topic branch into `main` (merged via Squash Merge after review).
- Follow **Conventional Commits** (`type(scope): description`, e.g., `feat(app): ...`, `fix(core): ...`, `docs: ... [skip ci]`). Note that repository docs, comments, and commit messages are written in Simplified Chinese with zero emojis, as specified in [AGENTS.md](../AGENTS.md).
- Domain-specific PR templates are located in [.github/PULL_REQUEST_TEMPLATE/](./PULL_REQUEST_TEMPLATE/) (`feature.md`, `bug_fix.md`, `docs.md`, `dependencies.md`, `refactor_perf.md`, `release.md`) and can be selected via `gh pr create --template <file>` or `?template=` in the compare URL.

## Security & Licensing

- This project is licensed under the [MIT License](../LICENSE). Prefer permissive compatible licenses (such as MIT / Apache-2.0) for new dependencies and verify with `cargo deny check`.
- Never commit real account tokens, passwords, personal absolute paths, or unsanitized launch logs.
- By participating, you agree to abide by the [Code of Conduct](./CODE_OF_CONDUCT.md). Please report security vulnerabilities privately as described in [SECURITY.md](./SECURITY.md).
