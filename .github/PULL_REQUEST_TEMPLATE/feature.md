# PR 说明（新特性 / 功能增强）

> 标题 `feat(<scope>): ……`（如 `feat(app)` / `feat(core)` / `feat(cli)`）；写清接口变化与依赖边界。空章节写「无」。

## 1. 做什么 / 为什么

<!-- 目标场景与动机：解决谁的什么问题。涉及架构决策时引用 docs/decisions/adr.md 或 docs/reference/architecture.md。 -->

## 2. 对外接口 / 交互变化

- 新增：
- 变更：
- 破坏性变更：无

## 3. 实现要点

<!-- 关键设计决策与取舍；确认仍保持单向依赖（silex-core 零 GPUI 依赖、#![forbid(unsafe_code)]）。 -->

## 4. 验证

- [ ] 新增测试：文件与用例名（覆盖主路径 + 边界）
- [ ] `cargo fmt --all -- --check` 通过
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` 通过
- [ ] `cargo test --workspace` 通过
- [ ] 涉及 UI / 文案时已同步 `zh-CN` / `en-US` 双语字典
- [ ] 若涉及认证或启动命令，确认敏感令牌仍严格走系统 Keyring 与 `LogSanitizer` 脱敏

## 5. 影响面与风险

<!-- 是否引入新外部依赖、是否影响旧版配置或既有 .minecraft 目录、回滚方式。 -->

## 6. 关联

<!-- 相关 Issue / 讨论 / MC-AuthKit 变更；无则写「无」。 -->
