# PR 说明（依赖变更）

> 标题 `chore(deps): ……`；Dependabot 的 PR 也按此核对。空章节写「无」。

## 1. 类型与范围

- [ ] 依赖升版（patch / minor）
- [ ] 依赖升版（major，已查阅上游 breaking changes）
- [ ] 依赖新增 / 移除 / 替换
- [ ] 工具链或 workspace 依赖配置调整（`Cargo.toml` / `rust-toolchain.toml`）

涉及依赖（crate → 旧版本 → 新版本）：

## 2. 红线与纪律复核

- [ ] 许可证兼容：新增依赖优先 MIT / Apache-2.0 等宽松许可，未引入 GPL 等强传染许可
- [ ] `Cargo.lock` 已一并更新且 diff 已人工复核
- [ ] 依赖边界未破坏：`silex-core` 保持零 GPUI 依赖与 `#![forbid(unsafe_code)]`
- [ ] `mc-authkit` 本地路径引用与所需 features 正常

## 3. 验证

- [ ] `cargo fmt --all -- --check` 通过
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` 通过
- [ ] `cargo test --workspace` 通过
- [ ] 行为等价性证据（上游 changelog 要点或关键路径实测）

## 4. 关联

<!-- 上游 Release / Issue / Dependabot PR 链接；无则写「无」。 -->
