# 架构设计

## 总体分层

`SilexLauncher` 采用 3-Crate Cargo Workspace，将核心启动器引擎与桌面 UI 运行时严格解耦：

```text
crates/silex-app  (GPUI + gpui-kit 1.0 + rust-i18n v4 + TokioRuntime 2A 桥接)
        |
        v
crates/silex-core (纯 Rust 核心引擎：零 GPUI 依赖，#![forbid(unsafe_code)])
        |
        +---> mc-authkit (本地路径 ../MC-AuthKit)
        |
crates/silex-cli  (极薄内部调试壳：仅依赖 silex-core，绕过 GPUI 快速联调)
```

## Crate 与模块职责

### `crates/silex-core`

| 模块路径 | 当前职责与边界 |
| --- | --- |
| `src/lib.rs` | `#![forbid(unsafe_code)]`，公共模块导出、兼容重导出（`mirror` / `sanitizer`）与核心错误类型汇聚 |
| `src/error.rs` | 强类型 `CoreError`（`thiserror`），不硬编码面向用户的本地化文案 |
| `src/config/{mod,model,paths,store,isolation}.rs` | 应用配置模型（含 `MirrorPolicy` / `ProxyConfig` / `IsolationPolicy`）、跨平台目录布局（`LauncherPaths`）、`ConfigStore` 原子持久化/损坏自愈，以及版本隔离策略解析（下沉至 `config` 以保持顶层模块严格单向 DAG，并在 `launch::isolation` 保留重导出） |
| `src/net/{mod,client,mirror,hash}.rs` + `downloader/{mod,attempt,types,progress}.rs` | 共享 `reqwest::Client` 构建器、`MirrorProvider` 域级镜像路由、流式 SHA-1/SHA-256 摘要校验与多源并发 `.part` 原子下载器 |
| `src/minecraft/{mod,manifest,version,rules,maven,libraries,assets,natives}.rs` + `installer/{mod,types,plan}.rs` | 原版 `version_manifest_v2` 清单与缓存、`<version>.json` 模型与 `rules` 引擎、Maven 坐标与依赖库/natives 路径安全校验、natives 防 Zip Slip 解压、资源索引去重任务与 `VanillaInstaller` 完整安装编排 |
| `src/auth/{mod,model,vault,store}.rs` + `keyring/{mod,backend}.rs` + `service/{mod,microsoft,yggdrasil}.rs` | 账号元数据模型、`CredentialVault` trait（`OsKeyringVault` 分键分片与 `InMemoryVault`）、`AccountStore` 原子持久化、微软/Yggdrasil/离线认证编排服务与 `mc-authkit` 导出 |
| `src/java/{mod,model,version,detect,windows,unix}.rs` | 跨平台 Java 运行时模型、主版本解析与匹配校验、Windows 注册表/常见路径与 Unix 目录扫描探测实现 |
| `src/instance/{mod,model,scanner}.rs` | 本地实例扫描（兼容 PCL2 / HMCL 目录与损坏目录容错）、单版本覆写配置（`silex-instance.toml`）原子持久化与合并解析 |
| `src/launch/{mod,isolation,authlib,sanitizer,encoding,runner}.rs` + `args/{mod,template}.rs` | 版本隔离重导出、`authlib-injector` 自动下载与注入、`LogSanitizer` 统一脱敏管线、新旧版模板参数引擎（`args/`）、UTF-8/GB18030 流解码（`encoding.rs`）与子进程托管/强杀（`runner.rs`） |
| `tests/{auth,config,instance,java,launch,minecraft,net}.rs` + 对应领域子目录 | 与 `src/` 7 个领域模块 1:1 镜像对应的外置测试套件（生产与测试物理分离，单目录平铺文件数 ≤ 8） |

### `crates/silex-app`

| 模块路径 | 当前职责与边界 |
| --- | --- |
| `src/main.rs` | 应用入口、`rust-i18n` 初始化、`gpui-kit` 应用启动、主窗口创建与外置单测入口（`tests/unit/mod.rs`） |
| `src/assets.rs` | 自定义 `SilexAssets` 资源源：内嵌原创燧石晶体 Logo SVG，并委托 `gpui_kit::assets::AllAssets` 提供全量 Lucide 图标 |
| `src/config.rs` | 官方默认公开 Azure `client_id` 定义及 `SILEX_MS_CLIENT_ID` 覆写读取 |
| `src/i18n.rs` | 系统 Locale 探测与运行时双语热切换（联动 `rust-i18n`） |
| `src/runtime.rs` | 方案 2A 极简 `TokioRuntime` 桥接（GPUI `Global` + `AbortOnDrop` 自动 `abort`） |
| `src/theme/{mod,tokens,palettes}.rs` | “燧石极简” Design Token、亮/暗双模语义色板、8 种强调色、阴影投影、平台字体与 `gpui-kit` 主题桥接 |
| `src/state/{mod,app,launch,logs,settings,throttle}.rs` + `{accounts,downloads,versions}/` | 纯状态 Entity/Global、与 `silex-core` 交互的统一异步动作编排、5,000 行环形脱敏日志缓冲区与 60 ms 节流合流通道 |
| `src/components/{mod,card,modal,pixel_art,progress,sidebar_nav,status,top_nav}.rs` | 零业务耦合的可复用 UI 积木库（含 8x8 像素方块/头像、带图标侧栏、胶囊子标签、三段内存条与统一模态框，严禁依赖 `silex-core` 或 `crate::state`） |
| `src/ui/{mod,shell,header,overlays}.rs` | 应用主壳层、56px 视觉居中一体化胶囊顶栏、4 项顶层路由、全局 Toast 栈与下载活动指示器 |
| `src/pages/{home,accounts,versions,downloads,settings,logs}/` | 按领域拆分的业务页面与独立实时脱敏日志窗口，仅消费 `state/`、`components/`、`theme/` 与 `t!()` |
| `locales/` | 编译期嵌入的 `zh-CN.yml` 与 `en-US.yml` 双语资源（`_version: 1`，键集一致性由单测强校验） |
| `tests/unit/mod.rs` | `silex-app` 外置单元测试套件（主题色板、节流通道、环形脱敏日志、双语键一致性与设置校验） |

### `crates/silex-cli`

| 模块路径 | 当前职责与边界 |
| --- | --- |
| `src/main.rs` | 极薄命令行入口、日志初始化与全局参数解析 |
| `src/commands/{mod,info,sanitize,download,java,launch}.rs` + `auth/{mod,microsoft,yggdrasil}.rs` | 按领域拆分的调试子命令（`info` 环境自检、`sanitize` 脱敏验证、`download list/install` 原版清单与下载安装调试、`auth/` 账号认证调试、`java` Java 探测与匹配调试、`launch` 启动参数预览与子进程托管调试） |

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
