# 架构设计

## 总体分层

`SilexLauncher` 自 v0.2 起采用 4-Crate Cargo Workspace（单向 DAG），将纯 Rust 核心引擎、内容生态引擎与桌面 UI 运行时严格解耦：

```text
crates/silex-app     (GPUI + gpui-kit 1.0 + rust-i18n v4 + TokioRuntime 2A 桥接)
        |
        +---> crates/silex-content (内容生态引擎：CAS 硬链接库 / SQLite / Modrinth / .mrpack)
        |             |
        v             v
crates/silex-core    (纯 Rust 核心引擎：零 GPUI、零 SQLite，#![forbid(unsafe_code)])
        |
        +---> mc-authkit (本地路径 ../MC-AuthKit)

crates/silex-cli     (极薄内部调试壳：依赖 silex-core + silex-content，绕过 GPUI 快速联调)
```

## Crate 与模块职责

### `crates/silex-core`（顶层 4 大语义域）

| 模块路径 | 当前职责与边界 |
| --- | --- |
| `src/lib.rs` | `#![forbid(unsafe_code)]`，4 域导出（`platform` / `auth` / `game` / `instance`）与过渡期兼容重导出（`config` / `net` / `java` / `minecraft` / `launch` / `mirror` / `sanitizer`） |
| `src/error.rs` | 强类型 `CoreError`（`thiserror`），不硬编码面向用户的本地化文案 |
| `src/platform/config/{mod,model,paths,store,isolation}.rs` | 应用配置模型（移除全局不隔离策略并兼容旧版 `config.toml` 平滑升级）、方案 A 路径布局（`StorageLayout` / `LauncherPaths`：`shared/`、`resources/`、`instances/`）与 `ConfigStore` 原子持久化/损坏自愈 |
| `src/platform/net/{mod,client,mirror,hash}.rs` + `downloader/{mod,attempt,types,progress}.rs` | 共享 `reqwest::Client` 构建器、`MirrorProvider` 域级镜像路由、流式 SHA-1/SHA-256 摘要校验与多源并发 `.part` 原子下载器 |
| `src/platform/java/{mod,model,version,detect,windows,unix}.rs` | 跨平台 Java 运行时模型、主版本解析与匹配校验、Windows 注册表/常见路径与 Unix 目录扫描探测实现 |
| `src/auth/{mod,model,vault,store}.rs` + `keyring/{mod,backend}.rs` + `service/{mod,microsoft,yggdrasil}.rs` | 账号元数据模型、`CredentialVault` trait（`OsKeyringVault` 分键分片与 `InMemoryVault`）、`AccountStore` 原子持久化、微软/Yggdrasil/离线认证编排服务与 `mc-authkit` 导出 |
| `src/game/minecraft/{mod,manifest,rules,maven,libraries,assets,natives}.rs` + `version/{mod,model,inherit,quick_play}.rs` + `installer/{mod,types,plan}.rs` | 原版 `version_manifest_v2` 清单与缓存、`<version>.json` 模型与 `inheritsFrom` 继承链拍平、`version_supports_quick_play` 兼容性判定、`rules` 引擎、Maven 坐标与依赖库/natives 路径安全校验、natives 防 Zip Slip 解压、资源索引去重任务与 `VanillaInstaller` 完整安装编排 |
| `src/game/loader/{mod,exec,fabric,service}.rs` + `processor/{mod,profile}.rs` + `neoforge/{mod,steps,types}.rs` + `forge/{mod,steps,types,legacy}.rs` + `optifine/{mod,types,metadata,patcher}.rs` | Mod Loader 安装器域：Fabric / NeoForge（1.20.1 过渡版与 1.20.2+ 现代版）/ Forge（现代 Processor 与经典 1.12.2 `versionInfo`）/ OptiFine（独立补丁与 Forge 共存）、共享受控子进程托管（`exec.rs`）与统一 `LoaderService` 门面 |
| `src/game/launch/{mod,isolation,authlib,sanitizer,encoding,runner}.rs` + `args/{mod,template}.rs` | 版本隔离重导出、`authlib-injector` 自动下载与注入、`LogSanitizer` 统一脱敏管线、新旧版模板参数引擎与 1.20+ QuickPlay 单人快捷启动（`args/`）、UTF-8/GB18030 流解码（`encoding.rs`）与子进程托管/强杀（`runner.rs`） |
| `src/instance/{mod,model,manifest,manager,scanner}.rs` + `world/{mod,model,nbt,utf8}.rs` | 方案 A 独立实例清单（`instance.toml`）、`LoaderSpec`、`InstanceManager` 完整 CRUD、扫描排序、游玩时长回写、单实例覆写配置，以及单人存档 GZip/原始 NBT 安全解析（含 Modified UTF-8 解码）与扫描摘要 |
| `tests/{auth,config,instance,java,launch,loader,minecraft,net}.rs` + 对应领域子目录 | 外置测试套件（生产与测试物理分离，单目录平铺文件数 ≤ 8） |

### `crates/silex-content`（内容生态引擎）

| 模块路径 | 当前职责与边界 |
| --- | --- |
| `src/lib.rs` | `#![forbid(unsafe_code)]`，严格单向依赖 `silex-core`，零 UI 依赖 |
| `src/error.rs` | 强类型 `ContentError`（透传 `CoreError`、I/O、摘要校验、SQLite 索引、元数据与依赖解析错误） |
| `src/store/{mod,model,blobs,link,metadata}.rs` | XMCL 式全局 CAS 仓库（`resources/blobs/<sha256[0..2]>/<sha256>` 三哈希流式落盘、只读保护与 GC）、跨平台硬链接/跨卷降级复制/ `.disabled` 启停原语，以及 6 类本地归档元数据解析器 |
| `src/store/index/{mod,schema,refs}.rs` | 基于 `rusqlite`（`bundled`）的 `resources/index.db` WAL 索引库、版本化 Schema 迁移、实例引用关联、关键词检索与孤儿查询 |
| `src/store/manager/{mod,sync,transfer,types}.rs` | `ResourceManager`：实例资源扫描与自动纳管、启停/移除、全局库一键复用、硬链接秒复制实例、外部 `.minecraft`/PCL/HMCL 导入与 GC 闭环 |
| `src/modrinth/{mod,client/}` + `model/{mod,project,search,version}.rs` + `installer/{mod,types,deps,download,update}.rs` | Modrinth v2 强类型 API 客户端（5 类搜索、facets、批量 SHA-512 反查、限流感知重试与响应体上限）、流式校验入库、传递 `required` 依赖解析（防环/菱形去重）与写时复制批量更新 |
| `src/modpack/{mod,model,extract,loader,mrpack,export}.rs` | `.mrpack` 整合包格式解析、防 Zip Slip / Zip Bomb 安全解压、自动安装原版 + Fabric/NeoForge/Forge、并发下载多源回退、以及命中 Modrinth 自动瘦身导出 |
| `tests/{smoke,store_blobs_and_link,store_metadata,store_index,store_manager,modrinth,modpack}.rs` + `tests/modrinth/` | 外置集成测试套件（覆盖 CAS 去重、硬链接、6 类元数据、SQLite 并发 WAL、自动纳管、秒复制、外部导入、Modrinth 客户端/依赖/CoW 更新、`.mrpack` 往返闭环与路径安全） |

### `crates/silex-app`

| 模块路径 | 当前职责与边界 |
| --- | --- |
| `src/main.rs` | 应用入口、`rust-i18n` 初始化、`gpui-kit` 应用启动、主窗口创建与外置单测入口（`tests/unit/mod.rs`） |
| `src/assets.rs` | 自定义 `SilexAssets` 资源源：内嵌原创燧石晶体 Logo SVG，并委托 `gpui_kit::assets::AllAssets` 提供全量 Lucide 图标 |
| `src/config.rs` | 官方默认公开 Azure `client_id` 定义及 `SILEX_MS_CLIENT_ID` 覆写读取 |
| `src/i18n.rs` | 系统 Locale 探测与运行时双语热切换（联动 `rust-i18n`） |
| `src/runtime/{mod,throttle}.rs` | 方案 2A 极简 `TokioRuntime` 桥接（GPUI `Global` + `AbortOnDrop` 自动 `abort`）与 60 ms 高频事件节流合流通道 |
| `src/theme/{mod,tokens,palettes}.rs` | “燧石极简” Design Token、亮/暗双模语义色板、8 种强调色、阴影投影、平台字体与 `gpui-kit` 主题桥接 |
| `src/state/{mod,app,settings}.rs` + `{accounts,instances,downloads,session}/` | 按 4 大业务域收拢的纯状态层：`accounts`（身份认证）、`instances`（实例 CRUD + `resources/` + `worlds.rs`）、`downloads`（原版清单 + `loader/` + `community/` + 任务队列）、`session`（启动管线 + 5,000 行脱敏日志） |
| `src/components/{mod,card,modal,motion,pixel_art,progress,sidebar_nav,status}.rs` + `top_nav/` | 零业务耦合的可复用 UI 积木库（含 8x8 像素方块/头像、带图标侧栏、胶囊子标签、三段内存条与统一模态框，严禁依赖 `silex-core` 或 `crate::state`） |
| `src/ui/{mod,shell,header,overlays}.rs` | 应用主壳层、56px 视觉居中一体化胶囊顶栏、4 项顶层路由、全局 Toast 栈与下载活动指示器 |
| `src/pages/{home,accounts,instances,downloads,settings,logs}/` | 按领域拆分的业务页面与独立实时脱敏日志窗口，仅消费 `state/`、`components/`、`theme/` 与 `t!()` |
| `locales/` | 编译期嵌入的 `zh-CN.yml` 与 `en-US.yml` 双语资源（`_version: 1`，键集一致性由单测强校验） |
| `tests/unit/{mod,i18n,app_helpers,state_v02,modrinth_ui,versions_tabs,export_and_settings}.rs` | `silex-app` 外置单元测试套件（主题色板、节流通道、环形脱敏日志、双语键一致性、社区筛选与设置校验） |

### `crates/silex-cli`

| 模块路径 | 当前职责与边界 |
| --- | --- |
| `src/main.rs` | 极薄命令行入口、日志初始化与全局参数解析 |
| `src/commands/{mod,info,sanitize,download,instance,java,launch}.rs` + `auth/{mod,microsoft,yggdrasil}.rs` + `content/{mod,resource}.rs` + `content/modrinth/{mod,pack}.rs` + `loader/mod.rs` | 按领域拆分的调试子命令（`info` 环境自检、`sanitize` 脱敏验证、`download` 原版清单与下载安装、`auth/` 账号认证、`java` 探测匹配、`launch` 启动预览与托管、`instance` 独立实例 CRUD、`resource` 全局资源库自动纳管/复用/秒复制/外部导入/GC、`modrinth` 社区检索/安装/更新与 `.mrpack` 导入导出、`loader` 四大 Mod Loader 列表查询与安装） |

## GPUI <-> Tokio 桥接契约（方案 2A）

1. 应用初始化时创建多线程 `tokio::runtime::Runtime`，封装为 `TokioRuntime` 注册进 GPUI `Global`。
2. **单次异步调用**：`TokioRuntime::spawn(cx, future)` 将 Future 派发到 Tokio 线程池，并在 GPUI `background_spawn` 中 `.await` 其 `JoinHandle`；利用 Drop Guard 保证 GPUI `Task` 被取消或丢弃时立即调用 `JoinHandle::abort()`。
3. **高频事件流**（下载进度、游戏实时日志）：`silex-core` 通过有界异步通道推送结构化事件，`silex-app` 按时间片（50–100 ms）批量聚合后再调用 `cx.notify()`，防止 120 FPS 渲染风暴。
4. 退出应用时显式调用带超时的 `shutdown_timeout`，防止残留后台任务阻塞进程关闭。

## 核心架构不变量

1. `silex-core` 永远不引入任何 GPUI 或 UI 相关依赖，且必须保持 Windows / macOS / Linux 三平台可编译。
2. `silex-core` 永远不硬编码 Azure `client_id`，所有认证配置由调用方显式传入。
3. 所有令牌凭据严格经由 `CredentialVault` 存入 OS Keyring；任何日志、错误回显与启动命令预览必须经过 `LogSanitizer`。
4. 全仓遵循 `unwrap_used = "deny"`、`expect_used = "deny"`、`panic = "deny"`。
