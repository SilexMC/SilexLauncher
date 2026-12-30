# SilexLauncher 统一任务入口（just）
# 查看全部命令：just --list

set windows-shell := ["powershell.exe", "-NoLogo", "-Command"]

# 默认列出所有可用命令
default:
    @just --list

# 安装本地 Git Hooks（pre-commit + commit-msg）
setup-hooks:
    git config core.hooksPath .githooks

# 格式化 Rust 与 TOML 代码
fmt:
    cargo fmt --all
    tombi format

# 仅检查 Rust 与 TOML 格式（不修改文件）
fmt-check:
    cargo fmt-check
    tombi format --check

# TOML 静态规范检查
lint-toml:
    tombi lint

# 核心引擎快速验证（跳过 GPUI，适合高频迭代）
check-core:
    cargo check-core

# 核心引擎 Clippy 检查
clippy-core:
    cargo clippy-core

# 核心引擎单元测试
test-core:
    cargo test-core

# 全量 Workspace Clippy 检查
clippy:
    cargo clippy-all

# 全量 Workspace 单元测试
test:
    cargo test-all

# 依赖合规、安全与许可证审计
deny:
    cargo deny check

# 提交前完整门禁（格式 + TOML + 静态架构门禁 + Clippy + 单测 + 依赖审计）
gate: fmt-check lint-toml arch-check clippy test deny

# 跨平台架构与卫生静态门禁（基于 xtask + syn AST：4-Crate 与全仓模块 DAG / 零 mod.rs / 零内联测试 / 零 #[allow] / unsafe 围栏 / 零 Emoji / 1000 行防巨石安全阀 / 7 语种 i18n 一致性）
arch-check:
    cargo xtask arch-check

# 仅运行 Crate 依赖边界与全仓模块单向 DAG 校验
check-dag:
    cargo xtask check-dag

# 仅运行 7 语种国际化键与占位符一致性校验
check-i18n:
    cargo xtask check-i18n

# 按 docs/README.md 触发器提示当前改动可能需要同步的工程文档（非阻断）
doc-sync:
    cargo xtask doc-sync

# 启动桌面应用（Debug 模式）
run-app:
    cargo run-app

# 构建 Release 正式发布包（桌面应用）
build-release:
    cargo build --release -p silex-app

# 预览未发布的变更日志
changelog-unreleased:
    git cliff --unreleased

# 重新生成完整 CHANGELOG.md
changelog:
    git cliff -o CHANGELOG.md
