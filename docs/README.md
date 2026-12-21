# SilexLauncher 文档总索引

本目录存放 `SilexLauncher` 的工程化动态文档。项目简介见 [README.md](../README.md)，仓库最高工程契约与本地门禁命令见 [AGENTS.md](../AGENTS.md)。

## 文档地图与更新触发器

| 文档 | 覆盖范围 | 必须更新的触发时机 |
| --- | --- | --- |
| [architecture.md](architecture.md) | 3-Crate 分层、模块职责、GPUI <-> Tokio 2A 桥接、核心不变量 | 增删模块、调整 crate 依赖、变更运行时桥接或状态流向 |
| [status.md](status.md) | v0.1 能力实现与测试覆盖活态看板 | 任何子系统进入骨架、实现或验证状态时 |
| [decisions.md](decisions.md) | 已拍板架构决策记录（ADR） | 新增架构决策、调整既有约束或推翻历史选型时 |
| [specs/auth-and-keyring.md](specs/auth-and-keyring.md) | `mc-authkit` 集成、OS Keyring 凭据存储、`client_id` 注入规则 | 修改账号编排、凭据抽象或认证配置时 |
| [specs/download-and-mirrors.md](specs/download-and-mirrors.md) | 版本清单、`MirrorProvider`（BMCLAPI + 官方回退）、SHA1 校验与并发下载 | 修改下载管线、镜像路由规则或代理配置时 |
| [specs/launch-and-isolation.md](specs/launch-and-isolation.md) | 版本隔离、Java 探测、`authlib-injector` 注入、进程托管与 `LogSanitizer` | 修改实例目录规则、Java 匹配、启动参数或日志脱敏时 |
| [specs/ui-design.md](specs/ui-design.md) | v0.1 视觉体系、双轨布局骨架、独立日志窗口契约与 `gpui-kit` 探针结论 | 调整主题 Token、导航壳层、多窗口策略或 UI 分层边界时 |
| [pitfalls.md](pitfalls.md) | GPUI / Windows / 协议 / 安全已知坑点与避坑基线 | 踩坑定位或修复非显而易见的运行时、平台或生态问题时 |

## 按角色推荐阅读路径

- **新协作者 / 新 AI 会话**：[AGENTS.md](../AGENTS.md) -> [architecture.md](architecture.md) -> [status.md](status.md) -> 目标规范文档。
- **推进核心下载与启动引擎**：[architecture.md](architecture.md) -> [specs/download-and-mirrors.md](specs/download-and-mirrors.md) -> [specs/launch-and-isolation.md](specs/launch-and-isolation.md) -> [pitfalls.md](pitfalls.md)。
- **推进账号与安全存储**：[specs/auth-and-keyring.md](specs/auth-and-keyring.md) -> [pitfalls.md](pitfalls.md)。
- **推进 GPUI 桌面端界面**：[architecture.md](architecture.md) -> [specs/ui-design.md](specs/ui-design.md) -> [decisions.md](decisions.md) -> [pitfalls.md](pitfalls.md)。

## 动态文档治理六条铁律

1. **代码即真理**：文档必须如实反映当前代码现状；修改能力、接口或依赖后，在同一提交中更新归属文档。
2. **只写当前真态，不写开发日记**：技术文档仅描述现行架构、契约与不变量，严禁夹杂日期流水账或阶段感慨；进度统一维护在 [status.md](status.md)。
3. **简体中文、零 Emoji**：`docs/` 下全部文档统一使用简洁准确的简体中文技术表述，严禁使用 Emoji。
4. **上下文友好长度**：单篇文档目标控制在 100 行以内，超出时按关注点拆分子文档，避免巨型文档污染上下文。
5. **单一事实源**：每条规则、契约或表格只在归属文档中定义一次，其他文档通过相对路径链接引用，不重复拷贝。
6. **脱敏示例原则**：文档与测试夹具中严禁出现真实账号令牌、密码、个人 UUID 或私有凭据（公开的桌面端 OAuth `client_id` 除外）。
