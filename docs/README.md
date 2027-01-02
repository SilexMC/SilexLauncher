# SilexLauncher 工程文档总索引

本目录存放 `SilexLauncher` 的现行架构、领域契约、开发指南与实战避坑记录。项目简介见 [README.md](../README.md)，AI 协作最高行为红线与本地门禁命令见 [AGENTS.md](../AGENTS.md)。

## 能力与文档速查

| 领域 | 归属 Crate | 现行能力摘要 | 规范 / 参考入口 |
| --- | --- | --- | --- |
| 架构与分层 | Workspace | 4-Crate 单向 DAG、模块分层边界、GPUI <-> Tokio 桥接与核心不变量 | [reference/architecture.md](reference/architecture.md) |
| 账号与凭据 | `silex-core` / `silex-app` | 微软 OAuth（Device Code / PKCE / 静默续期）、Yggdrasil、离线 UUIDv3、OS Keyring v2 分片存储 | [reference/specs/auth-and-keyring.md](reference/specs/auth-and-keyring.md) |
| 下载与加载器 | `silex-core` | 版本清单、BMCLAPI / MCIM 域级镜像与官方回退、并发校验原子下载、Fabric / NeoForge / Forge / OptiFine 安装与受控 Processor | [reference/specs/download-and-mirrors.md](reference/specs/download-and-mirrors.md) |
| 启动与隔离 | `silex-core` | 统一根目录布局、独立实例仓、Java 自动探测与托管下载、`inheritsFrom` 继承链、`authlib-injector`、脱敏采流、NBT 存档解析与 QuickPlay | [reference/specs/launch-and-isolation.md](reference/specs/launch-and-isolation.md) |
| 内容生态与缓存 | `silex-content` | CAS 硬链接资源库、SQLite 索引与元数据解析、远程资源缓存 v3（压缩/配额/滞后淘汰）、Modrinth v2、MCMOD 离线索引与 `.mrpack` 导入导出 | [reference/specs/content-and-cache.md](reference/specs/content-and-cache.md) |
| 皮肤与衣柜 | `silex-skin` / `silex-core` / `silex-app` | 纯 Rust CPU 软光栅 3D 渲染、盔甲与纹饰合成、皮肤库与离线回环皮肤注入服务、衣柜实时预览与外观工作台 | [reference/specs/skin-and-wardrobe.md](reference/specs/skin-and-wardrobe.md) |
| 桌面 UI 与壳层 | `silex-app` | 燧石极简主题系统、56px 一体化顶栏、双岛启动台、独立脱敏日志窗、系统托盘、7 语种 i18n 与 `gpui-kit` 交互约束 | [reference/specs/ui-design.md](reference/specs/ui-design.md) |
| 架构决策 | Repo | 已拍板核心技术选型与约束依据（ADR） | [decisions/adr.md](decisions/adr.md) |
| 开发与发布 | Repo | 工具链依赖、常用 `just` 任务、环境变量、测试组织与 CI / 发布流水线 | [guides/development.md](guides/development.md) |
| 实战避坑 | Repo | GPUI / Windows / 协议 / 安全已证实坑点与防回退基线 | [guides/pitfalls.md](guides/pitfalls.md) |

## 文档更新触发器

提交涉及以下领域变更时，须在同一提交中核对并同步对应文档（可运行 `just doc-sync` 自动检查提醒）：

| 文档 | 必须同步的变更时机 |
| --- | --- |
| [reference/architecture.md](reference/architecture.md) | 调整 Crate 依赖、模块分层边界、Tokio 桥接契约或核心架构不变量 |
| [reference/specs/auth-and-keyring.md](reference/specs/auth-and-keyring.md) | 修改账号编排、凭据抽象、Keyring 分片或 `client_id` 注入规则 |
| [reference/specs/download-and-mirrors.md](reference/specs/download-and-mirrors.md) | 修改下载管线、镜像路由、代理配置或 Mod Loader 安装器 |
| [reference/specs/launch-and-isolation.md](reference/specs/launch-and-isolation.md) | 修改目录布局、Java 匹配与托管下载、启动参数、NBT/QuickPlay 或日志脱敏 |
| [reference/specs/content-and-cache.md](reference/specs/content-and-cache.md) | 修改 CAS 硬链接存储、SQLite 索引、远程缓存策略、Modrinth / MCMOD 或 `.mrpack` |
| [reference/specs/skin-and-wardrobe.md](reference/specs/skin-and-wardrobe.md) | 修改 `silex-skin` 渲染管线、盔甲纹饰合成、皮肤库持久化或离线皮肤注入服务 |
| [reference/specs/ui-design.md](reference/specs/ui-design.md) | 调整主题 Token、顶栏/页面信息架构、独立日志窗、系统托盘或 `gpui-kit` 约束 |
| [decisions/adr.md](decisions/adr.md) | 新增架构决策、调整既有约束或推翻历史选型 |
| [guides/development.md](guides/development.md) | 变更构建依赖、环境变量、测试入口、CI 或打包发布流程 |
| [guides/pitfalls.md](guides/pitfalls.md) | 定位或修复非显而易见的平台、运行时、协议或安全坑点 |

## 文档治理原则

1. **只写现行真态**：描述当前已落地的架构、契约与不变量；不维护路线图、阶段进度表、提案草稿或开发日记，历史演进交由 `git log` 与 `CHANGELOG.md`。
2. **不手抄代码真相**：不罗列易腐烂的逐文件目录清单、具体函数签名或测试条数；代码拓扑与 DAG 规则以目录结构和 [xtask/src/rules.rs](../xtask/src/rules.rs) 为单一事实源。
3. **聚焦隐性知识**：优先沉淀看局部代码容易改坏的跨模块契约、协议边界、安全红线与性能不变量。
4. **单一事实源与零断链**：每条规则只在归属文档定义一次，跨文档使用相对路径引用，相对链接完整性由 `just arch-check` 静态校验。
5. **简体中文、零 Emoji、严禁真凭据**：全部文档使用简洁准确的简体中文，严禁 Emoji，示例严禁包含真实令牌、密码或私有凭据（公开桌面端 OAuth `client_id` 除外）。
