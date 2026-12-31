# 架构设计

## 总体分层

`SilexLauncher` 当前采用 4-Crate Cargo Workspace（单向 DAG），将纯 Rust 核心引擎、内容生态引擎、3D 皮肤软光栅渲染引擎与桌面 UI 运行时严格解耦：

```text
crates/silex-app     (GPUI + gpui-kit 1.0 + rust-i18n v4 + mimalloc + TokioRuntime 2A)
        |
        +---> crates/silex-content (内容生态引擎：CAS 硬链接库 / 缓存 / mcmod / Modrinth / .mrpack)
        |             |
        +---> crates/silex-skin    (纯 Rust 3D 皮肤软光栅引擎：零 GPUI、零异步、#![forbid(unsafe_code)])
        |             ^
        v             |
crates/silex-core    (纯 Rust 核心引擎：零 GPUI、零 SQLite，#![forbid(unsafe_code)])
        |
        +---> mc-authkit (crates.io 2.0.0)
```

## Crate 与模块职责

### `crates/silex-core`（11 顶层扁平域，严格单向 DAG）

采用 Rust 2024 `foo.rs + foo/` 规范，**零 `mod.rs`**、**零循环依赖**、**生产与测试物理分离**（单向 DAG 由 `just arch-check` 基于 `xtask` + `syn` AST 强制守护）：

```text
Layer 4 (编排与执行)    launch
                          |
Layer 3 (领域服务)      loader --> instance        updater (独立域)
                          |          |
Layer 2 (核心模型/协议) minecraft  skin --> auth
                          |          |        |
Layer 1 (基础设施)      config ------+--------+
                          |  \
                         java \
                          |    \
                          net --+
                          |
Layer 0 (零依赖原语)    sys (fs / id / memory / encoding / sanitizer)
                          |
                        error
```

| 模块路径 | 当前职责与边界 |
| --- | --- |
| `src/lib.rs` | `#![forbid(unsafe_code)]`，唯一权威扁平导出（`error` / `sys` / `net` / `java` / `config` / `auth` / `skin` / `minecraft` / `loader` / `instance` / `launch` / `updater` + `CoreError` / `Result`），已移除 `platform/`、`game/` 壳层与重复别名 |
| `src/error.rs` | 强类型 `CoreError`（`thiserror`），不硬编码面向用户的本地化文案 |
| `src/sys.rs` + `src/sys/{fs,id,memory,encoding,sanitizer}.rs` | Layer 0 零依赖原语：原子文件系统工具、安全 ID 校验（`validate_safe_id`）、系统内存探测（`InstanceMemoryProfile::from_instance_dir_with_bitness`）、UTF-8/GB18030 日志解码与统一 `LogSanitizer` 脱敏管线 |
| `src/net.rs` + `src/net/{policy,client,fetch,hash,mirror,downloader}.rs` + `mirror/{provider,rewrite,health}.rs` + `downloader/{engine,attempt,progress,types}.rs` | Layer 1 网络层：`ProxyConfig` / `MirrorPolicy` / `SourceMirrorMode` 策略、共享 `reqwest::Client` 构建器、有界拉取、`MirrorProvider` 域级镜像路由（BMCLAPI / MCIM）、流式 SHA-1/SHA-256 校验与多源并发 `.part` 原子下载器 |
| `src/java.rs` + `src/java/{model,version,detect,windows,unix,runtime}.rs` + `runtime/{manager,adoptium,zulu,mojang,archive,scan}.rs` | Layer 1 Java 层：跨平台 Java 运行时模型、主版本解析与匹配校验、Windows/Unix 目录扫描探测，以及 Adoptium / Zulu / Mojang 托管运行时自动下载与解压 |
| `src/config.rs` + `src/config/{model,paths,preferences,store,isolation}.rs` | Layer 2 配置层：应用配置模型（重导出 `net::policy`）、方案 A 路径布局（`StorageLayout` / `LauncherPaths`）、偏好与版本隔离策略、`ConfigStore` 原子持久化与损坏自愈（提供 `HttpClientOptions::from_app_config` / `DefaultMirrorProvider::from_app_config` 便捷构造） |
| `src/auth.rs` + `src/auth/{model,vault,store,keyring,service}.rs` + `keyring/{vault,backend,meta}.rs` + `service/{coordinator,persistence,microsoft,yggdrasil}.rs` | Layer 2 认证层：账号元数据模型（含 `SkinModelVariant` 归属）、`CredentialVault` trait（`OsKeyringVault` v2 分代分片与 `InMemoryVault`）、`AccountStore` 原子持久化、微软/Yggdrasil/离线认证编排服务 |
| `src/skin.rs` + `src/skin/{model,store,preview_cache,remote}.rs` + `remote/{dispatch,mojang,yggdrasil}.rs` | Layer 2 皮肤层（单向依赖 `auth`）：皮肤库模型（重导出 `auth::SkinModelVariant`）、本地持久化、Mojang/Yggdrasil 远程拉取与基于 `silex-skin` 的预览缓存 |
| `src/minecraft.rs` + `src/minecraft/{manifest,assets,deps,rules,version,installer}.rs` + `deps/{maven,libraries,natives}.rs` + `rules/{eval,pattern}.rs` + `version/{model,inherit,language,quick_play}.rs` + `installer/{runner,plan,types}.rs` | Layer 2 原版核心：清单与缓存、`<version>.json` 模型与 `inheritsFrom` 继承链、QuickPlay 判定、规则引擎、Maven/依赖库/natives 防 Zip Slip 解压、资源索引去重与纯共享库 `VanillaInstaller::install_shared` |
| `src/instance.rs` + `src/instance/{model,manifest,manager,scanner,id_alloc,lock,install,world}.rs` + `world/{parser,cursor,model,nbt,utf8}.rs` | Layer 3 实例层（单向依赖 `minecraft`）：方案 A `instance.toml` 清单、稳定 ID 分配、并发锁、`InstanceManager` CRUD、原版安装并创建实例的组合编排（`install.rs`），以及单人存档 GZip/NBT 安全解析 |
| `src/loader.rs` + `src/loader/{service,common,exec,processor,providers}.rs` + `processor/{runner,archive,profile}.rs` + `providers/{fabric,forge,neoforge,optifine}.rs` | Layer 3 Mod Loader 层：Fabric / Forge / NeoForge / OptiFine 四大加载器安装器、共享受控子进程托管（`exec.rs`，复用 `sys::{encoding,sanitizer}`）与统一 `LoaderService` 门面 |
| `src/launch.rs` + `src/launch/{args,authlib,prepare,runner,offline_skin}.rs` + `args/{builder,template}.rs` + `authlib/{injector,cache}.rs` + `runner/{process,stream}.rs` + `offline_skin/{server,protocol}.rs` | Layer 4 启动编排层：启动前环境准备（Java 探测解析、游戏语言写入、预启动命令与 Windows GPU 偏好）、新旧版模板参数引擎与 QuickPlay、`authlib-injector` 自动下载与注入、离线模式本地回环 Yggdrasil 皮肤服务与子进程托管/强杀 |
| `src/updater.rs` + `src/updater/{version,github,apply,replace,fallback,html_parse}.rs` | 独立自更新域：语义化版本比较、GitHub Release 查询、SHA-256 校验、跨平台二进制原子替换与 Web/Atom 回退解析 |
| `tests/integration.rs` + `tests/integration/{auth,config,instance,java,launch,loader,minecraft,net}.rs` | 单入口集成测试二进制（共 184 个集成测试，无 `mod.rs`、无孤儿文件） |
| `tests/unit/` | 1:1 镜像 `src/` 的白盒单元测试目录（共 45 passed + 1 ignored，通过生产文件单行 `#[cfg(test)] #[path = "..."] mod tests;` 挂载） |

### `crates/silex-skin`（纯 Rust 3D 皮肤软光栅渲染引擎）

采用 Rust 2024 `foo.rs + foo/` 规范，6 域严格单向 DAG（`error` / `texture` / `model` / `anim` / `raster` / `snapshot`），**零 `mod.rs`**、**零内联测试**、**零 GPUI 与异步依赖**（单向 DAG 由 `just arch-check` 强制守护）：

| 模块路径 | 当前职责与边界 |
| --- | --- |
| `src/lib.rs` | `#![forbid(unsafe_code)]`，对外统一导出 6 域模块与核心类型（`PlayerModel` / `AnimPlayer` / `Renderer` 等） |
| `src/error.rs` | 强类型错误定义（`SkinError` 等） |
| `src/texture.rs` | 皮肤纹理采样与格式适配（仅依赖 `error`） |
| `src/model.rs` + `src/model/{types,geometry,voxel,player}.rs` | Classic / Slim 骨骼模型类型、几何构建、外层体素化与披风/玩家模型装配 |
| `src/anim.rs` + `src/anim/{state,motion,sub_idle,player}.rs` | 角色动作状态、运动学插值、次级待机动作与动画播放器 |
| `src/raster.rs` + `src/raster/{camera,backdrop,framebuffer,triangle,scanline,resolve,pipeline}.rs` | 纯 CPU 软光栅管线：相机投影、背景绘制、帧缓冲、三角形装配、扫描线光栅化、抗锯齿解析与渲染流水线 |
| `src/snapshot.rs` | 离屏快照编码输出 |
| `tests/integration.rs` + `tests/integration/{fixtures,texture,model,anim,raster,snapshot}.rs` | 单入口集成测试二进制（1:1 镜像 `src/` 各域与共享夹具，零 `mod.rs`） |

### `crates/silex-content`（内容生态引擎）

采用 Rust 2024 `foo.rs + foo/` 规范，5 域严格单向 DAG（`store` / `cache` / `modrinth` / `mcmod` / `modpack` + `error`），**零 `mod.rs`**、**零 `src/` 内联测试**，所有内部子模块收紧为私有 `mod`（单向 DAG 由 `just arch-check` 强制守护）：

| 模块路径 | 当前职责与边界 |
| --- | --- |
| `src/lib.rs` | `#![forbid(unsafe_code)]`，严格单向依赖 `silex-core`，零 UI 依赖 |
| `src/error.rs` | 强类型 `ContentError`（透传 `CoreError`、I/O、摘要校验、SQLite 索引、元数据与依赖解析错误） |
| `src/store.rs` + `src/store/{model,blobs,hash,link,metadata,index,manager}` | XMCL 式全局 CAS 仓库（`blobs.rs` + `hash.rs` 三哈希流式落盘、只读保护与 GC）、硬链接/`.disabled` 启停原语、`metadata/{mod_formats,pack_formats,lenient_json}.rs` 归档解析器、`index/{schema,refs,snapshots}.rs` SQLite 索引库，以及 `manager/{types,sync,inspect,transfer,snapshot}.rs` 实例资源编排与快照回滚 |
| `src/cache.rs` + `src/cache/{types,policy,storage,remote,image}` | 远程资源缓存 v3：`storage/{schema,codec,counters,touches}.rs` 底层存储与自适应 Raw Deflate、`remote/{metadata_ops,image_ops,eviction,budget,candidates,maintenance}.rs` WAL 读写分离/分类隔离配额/滞后淘汰/维护、`image/{fetch,revalidation,codec,animated}.rs` 单飞去重/HTTP 304 复用/静态 WebP 与动图预算转码 |
| `src/mcmod.rs` + `src/mcmod/wire.rs` | MCMOD 百科离线索引检索、URL 构造与紧凑 Protobuf Varint Arena 加载 |
| `src/modrinth.rs` + `src/modrinth/{model,client,installer}` | Modrinth v2 强类型生态：`model/{project,search,version}.rs`、`client/{http,batch,dispatch,hedge,url}.rs`（常规调度与多候选源 GET 对冲分离）、`installer/{types,deps,download,update}.rs`（依赖解析、流式校验入库与 CoW 更新预检） |
| `src/modpack.rs` + `src/modpack/{model,archive,import,download,export,pack_writer,loader}.rs` | `.mrpack` 整合包引擎：安全解压、并发下载与回退、瘦身导出与原子 ZIP 写入、Loader 规格映射 |
| `tests/integration.rs` + `tests/integration/{common,error,store,cache,modrinth,modpack,mcmod}` | 单入口集成测试二进制（共 79 条测试，1:1 镜像 `src/`，零 `mod.rs`、零 `#[path]`） |

### `crates/silex-app`

采用严格 5 层单向无环 DAG（`shell` -> `features` -> `app` -> `ui` -> `infra`）、业务垂直切片（Feature-Sliced）与 Rust 2024 `foo.rs + foo/` 风格（全 crate `src/` 与 `tests/` 零 `mod.rs`、零内联测试，5 层、8 切片 DAG 与禁连依赖 `rusqlite` / `mc-authkit` / `winreg` 由 `just arch-check` 强制守护）：

| 模块路径 | 当前职责与边界 |
| --- | --- |
| `src/main.rs` | 极薄二进制入口：仅保留 `windows_subsystem`、`mimalloc` / `dhat` 全局分配器声明与 `silex_app::run()` 调用 |
| `src/lib.rs` | 应用库根入口：`rust-i18n` 初始化、5 层根模块（`infra` / `ui` / `app` / `features` / `shell`）、`pub fn run()` 与 `#[doc(hidden)] pub mod test_support` 最小测试导出面 |
| `src/infra.rs` + `src/infra/{allocator,assets,config,i18n,network,runtime}.rs`（含 `runtime/throttle.rs`） | L0 基础设施层（零内部上层依赖）：`mimalloc` 内存归还、`SilexAssets`、`client_id` 配置、7 语言探测与热切换、共享 HTTP/图片缓存构建与 `TokioRuntime` 桥接（含 60 ms 节流通道） |
| `src/ui.rs` + `src/ui/{format,icon_cache,theme,widgets,top_nav,skin_viewport}.rs` | L1 视觉设计系统层（仅依赖 `infra`）：通用体积格式化（`format_file_size`）、GPUI 图标 L1 LRU 缓存（`CachedIcon` / `IconLruCache`）、亮/暗双模 Token 与 8 强调色、`WindowBackdropMode`、通用无业务积木、弹簧胶囊导航与 `SkinViewport` 3D 软光栅视口 |
| `src/app.rs` + `src/app/{downloads,services,navigation,toast,preferences,maintenance,state,widgets}.rs`（含 `downloads/{loader,store,task}.rs` 与 `state/actions.rs`） | L2 应用内核层（仅依赖 `infra` 与 `ui`）：全局只读/单例服务、`DownloadStoreGlobal`（共享下载队列、原版清单与 Loader 选型模型）、`AppState`、`NavRoute` / `SettingsSection` 与依赖倒置钩子契约（`ConfigPersistHook` / `RouteTransitionHooks` / `TrayHooks` / `FeatureHooks` / `LogWindowOpener`）、全局 Toast 栈渲染、主题/语言/内存/分页偏好、启动后台缓存维护与共享 `render_instance_avatar` |
| `src/features.rs` + `src/features/{home,session,accounts,wardrobe,settings,downloads,instances,community}.rs` | L3 垂直切片业务域（**8 切片严格 3 层单向无环 DAG**，由 `just arch-check` 静态门禁守护）：底层基础域 `accounts` / `instances` 出度为 0，中层能力域 `wardrobe` / `session` / `community`（含独立 `CommunityView` 实体）单向依赖底层域与 L2 `app`，上层聚合域 `downloads` / `settings` / `home` 单向组合下层切片 |
| `src/shell.rs` + `src/shell/{bootstrap,launcher_shell,header,window_controls,tray,tray_windows}.rs` | L4 桌面壳层：`bootstrap.rs` 统一按确定顺序初始化全部 `Global` Store 并注入跨层钩子；`launcher_shell.rs` 托管主窗口路由与 `instances_page` 等视图；原生系统托盘收纳/销毁重建主窗口 |
| `locales/` | 编译期嵌入的 7 语言 YAML 资源（`zh-CN`、`zh-TW`、`en-US`、`ja-JP`、`ru-RU`、`es-ES`、`pt-BR`，`_version: 1`） |
| `tests/integration.rs` + `tests/integration/{infra,ui,features}.rs` | 单入口集成测试二进制，按 `infra` / `ui` / `features`（含 `features/community/` 7 文件）镜像 `src/` |

## GPUI <-> Tokio 桥接契约（方案 2A）

1. 应用初始化时创建多线程 `tokio::runtime::Runtime`，封装为 `TokioRuntime` 注册进 GPUI `Global`。
2. **单次异步调用**：`TokioRuntime::spawn(cx, future)` 将 Future 派发到 Tokio 线程池，并在 GPUI `background_spawn` 中 `.await` 其 `JoinHandle`；利用 Drop Guard 保证 GPUI `Task` 被取消或丢弃时立即调用 `JoinHandle::abort()`。
3. **高频事件流**（下载进度、游戏实时日志）：`silex-core` 通过有界异步通道推送结构化事件，`silex-app` 按时间片（50–100 ms）批量聚合后再调用 `cx.notify()`，防止 120 FPS 渲染风暴。
4. 退出应用时显式调用带超时的 `shutdown_timeout`，防止残留后台任务阻塞进程关闭。

## 核心架构不变量

1. `silex-core` 永远不引入任何 GPUI 或 UI 相关依赖，且必须保持 Windows / macOS / Linux 三平台可编译。
2. `silex-core` 永远不硬编码 Azure `client_id`，所有认证配置由调用方显式传入。
3. 所有令牌凭据严格经由 `CredentialVault` 存入 OS Keyring；任何日志、错误回显与启动命令预览必须经过 `LogSanitizer`。
4. `silex-skin` 强制 `#![forbid(unsafe_code)]`，保持零 GPUI / 零异步依赖，并在 `[profile.dev]` 与 `[profile.release]` 下均开启 `opt-level = 3`。
5. 全仓遵循 `unwrap_used = "deny"`、`expect_used = "deny"`、`panic = "deny"`、`let_underscore_must_use = "deny"`、`await_holding_lock = "deny"`、`await_holding_refcell_ref = "deny"` 及 `struct_excessive_bools = "warn"`（`max-struct-bools = 3`）。
6. `just arch-check`（`xtask` AST 静态门禁）强制守护：禁止薄重导出兼容壳、白名单外禁止 `std::os::unix::fs::symlink`、`async` 上下文禁止直接同步阻塞 I/O（`std::fs` / `rusqlite`）、`silex-app` `std::fs` 最小白名单与 `.detach()` 棘轮预算门禁。
