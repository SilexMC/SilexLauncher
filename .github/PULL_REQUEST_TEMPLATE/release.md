# PR 说明（发布）

> 标题 `build(release): ……`；本模板用于发布流水线、打包配置与版本字段调整。空章节写「无」。

## 1. 改了什么

<!-- 涉及发布链哪一环（build / test / artifact / SignPath 签名 / Release 资产）或哪些 Cargo.toml 字段。 -->

## 2. 发布面影响

- 涉及 crate 与版本号：
- 对 Windows 发行产物与代码签名（SignPath）配置的影响：
- 对 `mc-authkit` 依赖引用方式（本地路径 / git ref / crates.io）的影响：

## 3. 验证

- [ ] `cargo fmt --all -- --check` 通过
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` 通过
- [ ] `cargo test --workspace` 通过
- [ ] `cargo build --release -p silex-app` 通过
- [ ] 如修改了工作流 YAML，确认语法正确且未意外消耗 Actions 配额

## 4. 影响面与风险

<!-- 签名策略、Secrets / Variables 前置要求及回滚方式。 -->

## 5. 关联

<!-- 相关 Release / Workflow run / Issue；无则写「无」。 -->
