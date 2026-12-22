# 贡献指南

> 本页只做跳板。完整架构设计、工程契约与开发文档见 [AGENTS.md](../AGENTS.md) 与 [docs/README.md](../docs/README.md)。

## 开始之前

1. 先读 [AGENTS.md](../AGENTS.md)（红线、依赖边界与同步协议）和 [docs/README.md](../docs/README.md)（文档路由）。
2. 安装 Rust `stable` 工具链（仓库根目录 [rust-toolchain.toml](../rust-toolchain.toml) 已锁定组件 `rustfmt` 与 `clippy`）。
3. 研发期 `silex-core` 通过相对路径 `../MC-AuthKit` 消费 `mc-authkit`，请确保同级目录下已检出 [SilexMC/MC-AuthKit](https://github.com/SilexMC/MC-AuthKit)。

## 提交前门禁

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

只改核心引擎且不想编译 GPUI 时，可用 `cargo run -p silex-cli -- info` 快速验证。

## PR 与提交规范

- 建议通过分支 → PR → 审查后合入 `main`。
- 提交信息遵循 `type(scope): 描述`（如 `feat(app)`、`fix(core)`、`docs(ui)`、`chore(github)`）。
- PR 模板位于 [.github/PULL_REQUEST_TEMPLATE/](./PULL_REQUEST_TEMPLATE/)，按领域拆分为 `feature.md` / `bug_fix.md` / `docs.md` / `dependencies.md` / `refactor_perf.md` / `release.md`，不会被自动带入；可通过 `gh pr create --template <文件名>` 或 compare URL 的 `?template=` 指定。

## 安全与许可证

- 本项目基于 [MIT License](../LICENSE) 开源；新增依赖请优先选用 MIT / Apache-2.0 等宽松许可。
- 严禁提交真实账号令牌、密码、个人绝对路径或未脱敏的启动日志。
- 参与即同意 [行为准则](./CODE_OF_CONDUCT.md)；安全漏洞请按 [安全政策](./SECURITY.md) 私密上报。
