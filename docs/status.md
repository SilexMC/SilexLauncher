# 实现与验证状态看板

本文件实时追踪 `SilexLauncher` 各阶段（当前 workspace 版本 `1.5.0`，4-Crate 架构）各子系统的工程进度。每当某能力状态变化时，必须在同一提交中更新本表。

状态图例：`规划中`（仅设计约定） | `已建骨架`（类型/trait/模块已落位且编译通过） | `已实现`（核心运行逻辑完成） | `已验证`（通过自动化测试或端到端联调）

## 阶段 0：工程骨架与基础闭环

| 能力项 | 所属 Crate | 状态 | 说明 |
| --- | --- | --- | --- |
| 3-Crate Cargo Workspace 与 Lint 红线 | Workspace | 已验证 | `silex-core` / `silex-app` / `silex-cli` 联编、格式与 Clippy 门禁就绪 |
| 动态 `AGENTS.md` 与 `docs/` 文档体系 | Repo | 已验证 | 简体中文、零 Emoji、变更触发矩阵与 ADR 就绪 |
| `mc-authkit` 依赖接入 | `silex-core` | 已验证 | 已接入 crates.io `mc-authkit 2.0.0` 并启用全特性 + `loopback-server` |
| GPUI + `gpui-kit 1.0` 空壳窗口 | `silex-app` | 已验证 | 最小主界面骨架、亮/暗主题基础与中文标题就绪 |
| GPUI <-> Tokio 桥接（方案 2A） | `silex-app` | 已验证 | `TokioRuntime` Global、Drop 自动 `abort` 与单测验证 |
| `rust-i18n` v4 多语言框架 | `silex-app` | 已验证 | 编译期 YAML 语言包加载与系统 Locale 探测就绪；已扩展至 7 种内置语言（`zh-CN` / `zh-TW` / `en-US` / `ja-JP` / `ru-RU` / `es-ES` / `pt-BR`） |
| `silex-cli` 调试壳 | `silex-cli` | 已移除 | 早期用于跳过 GPUI 联调核心引擎，现已随测试体系与桌面端完备而移除（见 ADR-013） |

## 阶段 1：核心引擎地基（`silex-core` + `silex-cli`）

| 能力项 | 所属 Crate | 状态 | 说明 |
| --- | --- | --- | --- |
| 核心引擎与 CLI 树形化目录结构 | `silex-core` / `silex-cli` | 已验证 | 已拆分为 `config/`、`net/`、`minecraft/`（含 `installer/`）、`auth/`、`java/`、`launch/` 与 `commands/`，完成防腐体检站 #1 且消除 `config` <-> `net` 循环依赖 |
| 配置持久化与版本隔离目录解析 | `silex-core` | 已验证 | 已实现 `ConfigStore` 原子写盘（`.tmp` + `sync_all` + `rename`）、TOML 损坏 `.corrupted.bak` 自愈与实盘单测，并接入 `silex-cli info` |
| 账号编排与 OS Keyring `CredentialVault` | `silex-core` / `silex-cli` | 已验证 | 已实现 `OsKeyringVault`（`keyring 4.2` 分键 1024B 分片规避 Windows 2560B 上限）、`AccountStore` 原子存储与 `AccountService`（离线 / 微软 Device Code & PKCE & 静默续期 / Yggdrasil ALI 探测、多角色选择与 `validate`/`refresh`），接入 `silex-cli auth` 并通过 `wiremock` 全量集成测试 |
| 共享 HTTP 客户端构建器（UA / 代理 / 超时） | `silex-core` | 已验证 | 已实现 `HttpClientOptions`、`validate_proxy_url` 与 `build_http_client`（支持 System / Direct / HTTP / HTTPS / SOCKS5 代理），可共享注入 `mc-authkit` 与下载器 |
| `MirrorProvider`（BMCLAPI + 官方回退） | `silex-core` | 已验证 | 已实现域级路由重写并与 `Downloader` 串联自动回退与指数退避重试 |
| 多源并发 SHA1/SHA256 原子下载器 | `silex-core` | 已验证 | 已实现 `hash` 流式校验与 `Downloader`（`Semaphore` 并发限流、已校验秒跳过、`.part` 原子写盘、取消清理与 6 项 `wiremock` 集成测试） |
| 原版清单、版本元数据解析与完整下载编排 | `silex-core` / `silex-cli` | 已验证 | 已实现 `version_manifest_v2` 缓存拉取、`<version>.json` + `rules` 引擎、`libraries`/natives 路径安全解析、`assetIndex` 去重任务、`VanillaInstaller` 编排与 `silex-cli download list/install`（全量 `wiremock` 端到端闭环 + 真实清单联调通过） |
| Java 自动探测与版本匹配校验 | `silex-core` / `silex-cli` | 已验证 | 已实现 Windows 注册表/常见路径 + Unix 目录扫描、`release`/`java -version` 解析、Java 8 精确匹配与现代版本最小兼容高版本匹配，并接入 `silex-cli java` |
| 本地实例扫描与单版本覆写配置（`instance/`） | `silex-core` | 已验证 | 已实现本地版本目录扫描（兼容 PCL2/HMCL 目录与损坏目录容错）、`silex-instance.toml` 原子持久化及全局/单版本合并解析 |
| `authlib-injector` 自动下载与注入 | `silex-core` | 已验证 | 已实现经 `MirrorProvider` 拉取 `latest.json`、强制 SHA-256 校验缓存至 `<cache_dir>/authlib-injector.jar` 与 `AuthlibInjectorSpec`（`-javaagent` + `prefetched` Base64）JVM 参数构造，通过 `wiremock` 镜像回退与篡改拒绝测试 |
| 子进程托管（`CREATE_NO_WINDOW`）与实时日志 | `silex-core` / `silex-cli` | 已验证 | 已实现 `natives.rs` 防 Zip Slip 解压、`args.rs` 新旧版模板参数引擎、`encoding.rs` UTF-8/GB18030 解码、`runner.rs` 托管与强杀，并接入 `silex-cli launch` |
| `LogSanitizer` 统一脱敏管线 | `silex-core` | 已验证 | 已实现精确凭据替换与 `--accessToken` / `Bearer` / JWT 兜底脱敏，并全链路接入 `LaunchCommand` 脱敏预览/`Debug` 与 `runner.rs` 双流实时脱敏 |

## 阶段 2：桌面 UI 闭环（`silex-app`）

| 能力项 | 所属 Crate | 状态 | 说明 |
| --- | --- | --- | --- |
| UI 设计规范与 `gpui-kit` 四项技术探针 | `silex-app` | 已验证 | 完成 Gate-UI 原创“燧石极简”设计定型、四项探针与 `../DesignPrototype/` 全套交互原型正式冻结，规范与打磨备忘见 `docs/reference/specs/ui-design.md` |
| 主题 Design Token、状态层与 60ms 节流桥接 | `silex-app` | 已验证 | 已实现 `theme/`（亮暗双模 + 8 强调色）、`state/`（子域实体 + 5,000 行日志环缓冲 + 60 ms 节流合流）并通过单测 |
| 通用 UI 积木库、主壳层路由与多语言字典体系 | `silex-app` | 已验证 | 已实现 `components/`（零业务耦合积木）、`ui/`（56px 一体化胶囊顶栏、Toast 栈、全局下载活动指示器与 4 路由主壳层）及 7 语言键集一致性校验 |
| 首页双岛启动台与灵动状态岛 | `silex-app` | 已验证 | 已实现 `pages/home/` 左 62% 纯净启动岛台、右 38% 快捷切卡与右下角滚轮轮替灵动状态岛，完整对接 `state/session/` |
| 顶栏账号浮层小菜单与添加账号弹窗 | `silex-app` | 已验证 | 已实现 `pages/accounts/` 244px 账号浮层、`⇄` 原地切号、UUID 复制、衣柜快捷入口与微软 Device Code/PKCE、Yggdrasil（多角色）及离线弹窗 |
| 实例库磁贴网格、四标签详情与下载中心 | `silex-app` | 已验证 | 已实现 `pages/instances/` 磁贴网格与四标签详情（内容/世界/单版本设置覆写/导出），以及 `pages/downloads/` 清单筛选与 60 ms 节流并发任务队列 |
| 独立实时脱敏日志窗口与全局设置页 | `silex-app` | 已验证 | 已实现 `pages/settings/` 8 项分区设置（新增「更新」）与 `config.toml` 原子落盘，以及 `pages/logs/` 独立 5,000 行虚拟滚动脱敏日志窗口；通过防腐体检站 #3 全量审计 |

## v0.2 阶段 A：架构收拢与方案 A 底座重构

| 能力项 | 所属 Crate | 状态 | 说明 |
| --- | --- | --- | --- |
| 4-Crate 单向 DAG、`silex-core` 4 域收拢与 `silex-content` 建壳 | Workspace / `silex-core` / `silex-content` | 已验证 | 落地 ADR-008：`silex-core` 收拢为 `platform / auth / game / instance` 4 域，建立 `silex-content` 零 `unsafe` 壳 crate，移除全局不隔离策略并验证旧 `config.toml` 平滑升级与方案 A `StorageLayout` 路径解析 |
| 方案 A 独立实例清单模型与管理器 | `silex-core` / `silex-cli` | 已验证 | 实现 `InstanceManifest`（`instance.toml`）、`LoaderSpec`、`InstanceManager` 完整 CRUD（按最后游玩时间排序、改名不动目录、同名显示名无冲突、损坏清单容错跳过）并接入 `silex-cli instance` |
| 原版安装器与启动链路方案 A 适配 | `silex-core` | 已验证 | `InstallOptions::for_storage` 将共享资产写入 `shared/{assets,libraries,versions}` 并自动初始化 `instances/<id>/`；`LaunchOptions::for_instance` 与 `spawn_instance_process` 恒定隔离 `--gameDir` / `natives/` 并在退出时自动回写游玩时长与最后游玩时间 |

## v0.2 阶段 B：XMCL 式全局内容寻址资源库与硬链接引擎

| 能力项 | 所属 Crate | 状态 | 说明 |
| --- | --- | --- | --- |
| CAS 全局文件仓库与跨平台硬链接原语 | `silex-content` | 已验证 | `store/{model,blobs,link}.rs` 实现 `resources/blobs/<sha256[0..2]>/<sha256>` 单遍三哈希流式落盘、只读保护与 GC，支持同盘 NTFS/Unix 硬链接、跨卷可写句柄原子降级复制与 `.disabled` 启停 |
| 6 类本地模组与资源包元数据解析器 | `silex-content` | 已验证 | `store/metadata.rs` 纯 Rust 解析 `fabric.mod.json`、`neoforge.mods.toml`、`mods.toml`、`mcmod.info`、`pack.mcmeta`（自动区分资源包/数据包）与光影包特征，含 2 MiB 读取上限与畸形归档容错回退 |
| 嵌入式 SQLite 资源索引库（`index.db`） | `silex-content` | 已验证 | `store/index/{mod,schema,refs}.rs` 基于 `rusqlite`（`bundled`，零外部 DLL）实现 WAL 模式、版本化迁移、幂等 upsert、Modrinth 缓存保留、多维检索与 4 线程并发读写测试 |
| 实例资源自动纳管、秒复制、外部导入与 GC | `silex-content` / `silex-cli` | 已验证 | `store/manager/{mod,sync,transfer,types}.rs` 实现手动拖入自动纳管与原地硬链接去重、启停/移除、全局库复用、硬链接秒复制实例、外部 `.minecraft`/PCL/HMCL 导入、Windows 安全删实例与 GC 闭环，接入 `silex-cli resource` 并通过【防腐体检站 #1】全量审计 |

## v0.2 阶段 C：版本继承链与四大 Mod Loader 安装器

| 能力项 | 所属 Crate | 状态 | 说明 |
| --- | --- | --- | --- |
| `version.json` `inheritsFrom` 继承链合并引擎 | `silex-core` | 已验证 | 拆分 `game/minecraft/version/{mod,model,inherit}.rs` 保持目录 ≤ 8 文件；实现多层拍平（防环/限深/路径校验）、Maven 键覆盖、`arguments`/`minecraftArguments` 合并与 `effective_jar_id()` Classpath 打通 |
| Fabric 安装器与镜像源 Loader 路由 | `silex-core` | 已验证 | 扩展 `ResourceKind::LoaderMetadata` 及 Fabric/NeoForge/Forge Maven 镜像重写；实现 `game/loader/{mod,fabric}.rs`（列表查询、profile 原子落盘、并发库下载与实例 `update_loader` 绑定）并通过 `wiremock` 端到端测试 |
| NeoForge 安装器与受控 Processor 框架 | `silex-core` | 已验证 | 新增 `CoreError::ProcessorFailed`；实现 `game/loader/processor/{mod,profile}.rs`（防 Zip Slip、Manifest 续行解析、预期输出 SHA-1 跳过/复核、无黑窗脱敏采流）与 `game/loader/neoforge/{mod,types}.rs`（兼容 1.20.1 过渡版与 1.20.2+ 现代版），通过跨平台子进程桩与 `wiremock` 端到端测试 |
| Forge 安装器（现代 + 经典 1.12.2） | `silex-core` | 已验证 | 扩展 `files.minecraftforge.net` `#<mc>` 镜像路由；实现 `game/loader/forge/{mod,types,legacy}.rs`，兼容 BMCLAPI 与官方列表、现代 1.13+ Processor 与经典 1.12.2 `versionInfo` universal JAR 提取（含 `clientreq: false` 过滤、HTTP 升级 HTTPS 与防 Zip Slip），通过端到端测试 |
| OptiFine 安装器、统一 `LoaderService` 门面与 `silex-cli loader` | `silex-core` / `silex-cli` | 已验证 | 实现 `game/loader/optifine/{mod,types,metadata,patcher}.rs`（独立补丁模式与 Forge 共存模组模式）、`game/loader/service.rs` 统一门面与 `silex-cli loader list/install`（支持 `--forge-mod` 自动纳管硬链接）；端到端单测与 BMCLAPI 真实列表联调全通 |
| 防腐体检站 #2（阶段 C 审计收口） | `silex-core` / `silex-cli` | 已验证 | 完成独立只读审计并清零全部 P0/P1 阻断项：NeoForge 过滤已解压内嵌库并双重拒绝 `47.1.82`、抽取 `loader::exec` 共享无黑窗脱敏子进程（含 4 KiB 行截断）与 `TempWorkDirGuard`、强化 `validate_safe_id` 与路径控制字符/保留字符校验、增加 16 MiB 元数据响应体与 512 MiB 累计解压上限、拆分 `optifine/metadata.rs` 与 `tests/loader/common.rs` 使全部文件 ≤ 400 行 |

## v0.2 阶段 D：Modrinth 社区生态、整合包与世界 NBT

| 能力项 | 所属 Crate | 状态 | 说明 |
| --- | --- | --- | --- |
| Modrinth v2 强类型 API 客户端 | `silex-content` | 已验证 | 实现 `modrinth/{mod,model}.rs` 与 `client/{mod,http}.rs`，支持 5 类搜索与 facets、详情/版本筛选、批量 SHA-512 反查与更新检测、`429`/`5xx` 限流感知重试、取消与 16 MiB 响应体上限；通过 `wiremock` 单测 |
| Modrinth 安装器、前置依赖解析与 CoW 更新 | `silex-content` | 已验证 | 实现 `modrinth/installer/{mod,types,deps,download,update}.rs`，支持流式 SHA-512/SHA-1 校验入库、传递 `required` 依赖解析（防环/菱形去重/跳过已存在）、存档数据包挂载与不污染其他实例的写时复制更新；通过 `wiremock` 端到端测试 |
| `.mrpack` 整合包导入导出与 `silex-cli modrinth` | `silex-content` / `silex-cli` | 已验证 | 实现 `modpack/{mod,model,extract,mrpack,export}.rs`（防 Zip Slip / Zip Bomb、自动安装原版 + Fabric/NeoForge/Forge、并发下载多源回退、Modrinth 反查自动瘦身导出与原子写盘）并接入 `silex-cli modrinth` 全套子命令；通过往返闭环与安全边界测试 |
| 世界存档 NBT 解析与 1.20+ QuickPlay 快捷启动 | `silex-core` / `silex-cli` | 已验证 | 新增 `flate2` 纯 Rust 依赖，实现 `instance/world/{mod,model,nbt,utf8}.rs`（预检+有界读取 16 MiB、深度 64、`TAG_List(TAG_End)` 炸弹拦截、Modified UTF-8 解码与容错排序扫描）、1.20+ `--quickPlaySingleplayer` 校验/规则展开/兜底注入与 `silex-cli instance worlds` / `launch --quick-play-world` |
| 防腐体检站 #3（核心引擎与内容生态 v0.2 封板） | `silex-core` / `silex-content` / `silex-cli` | 已验证 | 独立只读审计后清零全部 P0/P1 阻断项：拆分 `modrinth/model/` 与 `world/utf8.rs`、`read_nbt_file` 改预检有界读取、拆分 4 个 Loader `install` 与 3 个 CLI `run` 超长函数、清理 `modpack/extract.rs` 冗余语句并同步全部文档与 `lib.rs` |

## v0.2 阶段 E：`silex-app` UI 全量接入与防腐封板

| 能力项 | 所属 Crate | 状态 | 说明 |
| --- | --- | --- | --- |
| 状态层方案 A 升级与 60ms 节流接入 | `silex-app` | 已验证 | 升级 `VersionStoreState` 对接 `InstanceManager`（按最后游玩时间排序、Loader 徽标与游玩时长），新增 `ResourcesStore`、`ModrinthStore` 与 `WorldsStore`，全链路异步非阻塞并通过 60 ms 节流通道联动灵动状态岛 |
| 下载页四大 Loader 配置与 Modrinth 5 类社区检索 | `silex-app` | 已验证 | 接入 Fabric / NeoForge / Forge / OptiFine 真实版本列表与联合安装；实装 Modrinth 5 类资源检索、两行筛选、分页、详情页版本分组折叠、目标实例/存档选择、前置依赖检查与一键硬链接安装 |
| 实例页 4 标签全真实化与全局资源库统计 | `silex-app` | 已验证 | 实装「内容」（自动纳管/启停/移除/导入/全局复用/更新检查/GC）、「世界」（NBT 缩略图与 QuickPlay 快捷启动）、「设置」（改名不动目录/硬链接秒复制/自定义图标/两步确认删除/外部 `.minecraft` 与 `.mrpack` 导入）与「导出」（`.mrpack` 瘦身导出）；全局设置页接入方案 A 说明与 `resources/blobs/` 占用统计/GC |
| 防腐体检站 #4（`silex-app` v0.2 全量防腐审计） | `silex-app` / `silex-core` | 已验证 | 独立只读审计确认 4-Crate 单向依赖、UI 零同步阻塞、凭据零泄露、双语键集 100% 对称、零 Emoji；清零全部 P0 阻断项并完成方案 2 领域重排：`runtime/{mod,throttle}.rs` 下沉并发底座、`state/` 顶层收敛为 `accounts` / `instances`（含 `resources/` 与合并后的 `worlds.rs`）/ `downloads`（含 `loader/` 与 `community/`，消除 `modrinth` 供应商名泄漏）/ `session`（含 `logs.rs`），`pages/versions/` 同步更名为 `pages/instances/`，`locales/` 清理 81 个孤儿键（此后新增衣柜/更新/多语言，当前活跃键数以语言包为准） |

## v1.0.0 新增子系统与发布能力

| 能力项 | 所属 Crate | 状态 | 说明 |
| --- | --- | --- | --- |
| 3D 皮肤软光栅引擎 `silex-skin` | `silex-skin` | 已验证 | 新增第 5 个 workspace crate，后收敛为 4-Crate 中的纯 Rust 3D 渲染引擎，零 `unsafe`、零 GPUI/异步依赖，dev/release 均开启 `opt-level = 3` |
| 皮肤管理、衣柜页与离线本地皮肤服务 | `silex-core` / `silex-app` | 已验证 | `silex-core/src/skin/`（`model` / `store` / `preview_cache` / `remote/{mojang,yggdrasil}`）与 `game/launch/offline_skin.rs`（本地回环 Yggdrasil 皮肤服务）；`silex-app` 新增 `components/skin_viewport/`、`state/accounts/skin_cache.rs` 与 `pages/wardrobe/`，支持离线账号绑定本地皮肤与游戏内注入 |
| 自动 Java 运行时下载 | `silex-core` / `silex-app` | 已验证 | `silex-core/src/platform/java/runtime/{adoptium,zulu,mojang,archive,scan}.rs` 与 `silex-app/src/pages/settings/java_download.rs`，支持托管下载至 `shared/runtimes/` |
| 启动器自更新 | `silex-core` / `silex-app` | 已验证 | `silex-core/src/platform/updater/{github,apply,version}.rs`、`silex-app/src/pages/settings/update/` 及启动期 `cleanup_old_binary()` 旧二进制清理 |
| 社区资源缓存与 `mcmod` 支持 | `silex-content` | 已验证 | 新增 `silex-content/src/cache/{eviction,image,image_codec,metadata,schema,types}.rs`（图片与元数据缓存淘汰）及 `silex-content/src/mcmod/` |
| `mimalloc`、窗口控制与多平台发布打包 | `silex-app` / Repo | 已验证 | `silex-app/src/main.rs` 接入 `mimalloc::MiMalloc` 全局分配器，`ui/window_controls.rs` 独立窗口控制；`packaging/`（Linux `.desktop` / 保留 macOS `Info.plist.in`）与 `.github/workflows/release.yml` Windows / Linux 双平台构建及 `SHA256SUMS.txt`（暂缓 macOS runner） |
| 平台基础能力与实例并发锁 | `silex-core` | 已验证 | 新增 `platform/{fs.rs,memory/}`、`instance/{id_alloc.rs,lock.rs}` 与 `platform/net/mirror/`（含 MCIM 社区镜像路由） |
| 7 语言国际化与窗口毛玻璃/弹簧动效 | `silex-app` | 已验证 | 扩展 `locales/` 至 7 语言（`zh-CN` / `zh-TW` / `en-US` / `ja-JP` / `ru-RU` / `es-ES` / `pt-BR`），接入 `WindowBackdropMode`（4 模式）与 `Spring` 动画组件 |
| 系统性内存与分配热点优化（H1–H6） | `silex-skin` / `silex-content` / `silex-app` | 已验证 | 落地 6 大热点优化：3D 皮肤纯前景跳过 `bg_premul` 与 `resolve_into_bgra` 直出（保持 60 fps）；动图流式逐帧解码 + `Limits` 护栏（16 帧 / 1 MiB）；社区列表固定行高视口裁剪与零 `SearchHit::clone`；筛选条 `cached_mc_versions` 消除 `manifest.clone`；详情页 `Arc` + 索引化 `CachedDetailGroups` 零克隆渲染；`remote_cache.db` PRAGMA/`auto_vacuum = INCREMENTAL`/32+96 MiB 分项配额与硬 TTL、`McModDatabase` Arena 紧凑化、离页状态裁剪及 `mimalloc 3.7` 安全空闲页归还 |
| 远程资源缓存系统 v3 智能化重构 | `silex-content` / `silex-app` | 已验证 | 完成 5 阶段落地：SQLite Schema v2->v3 迁移（自动清理旧 `modrinth:versions` 并 `VACUUM`）；零新增依赖复用 `flate2` 实现 `>= 1024B` 自适应 Raw Deflate 透明压缩与损坏自愈；`peek_metadata_meta` 轻量预检与 `put_metadata_batch` 单事务批量写入；分类隔离配额 + 100%/85% 滞后高低水位 + 2 MiB 单条准入 + 价值感知排序与 `pinned` 实例保活；WAL 读写连接分离 + 内存合并 LRU Touch + `ImageCache` HTTP 304 复用闭环；`silex-app` 接入悬停 250ms 防抖零写盘热槽、L1 内存热缓存、详情单飞去重、离线 Stale-If-Error 降级、哈希负缓存（`modrinth:hash_miss`）与诚实磁盘占用统计 |
| `silex-app` 目录拓扑垂直切片重构 | `silex-app` | 已验证 | 完成 Wave 0\~14B：引入 `src/lib.rs` + 极薄 `src/main.rs`，收口 5 层单向 DAG（`shell` -> `features` -> `app` -> `ui` -> `infra`），8 大业务域垂直切片并独立 7 个 GPUI `Global` Store，清零全部超 400 行文件与反向依赖；全 crate `src/` 与 `tests/` 实现零 `mod.rs`、零内联测试、每目录 <= 8 个 `.rs` 文件，并重组为单入口 `tests/integration.rs`（69 passed） |
| 移除 `silex-cli` 调试壳 | Workspace | 已验证 | 移除 `crates/silex-cli`、`clap` 依赖、`run-cli` 入口与 CI/文档引用，Workspace 收敛为 4-Crate（`silex-core` / `silex-content` / `silex-skin` / `silex-app`，见 ADR-013） |
| `silex-content` 源码与测试目录拓扑深度重组 | `silex-content` | 已验证 | 全面落地 Rust 2024 `foo.rs + foo/` 规范与 5 域私有化门面（`store` / `cache` / `modrinth` / `modpack` / `mcmod`），拆分超限文件（最大生产文件 352 行），引入极简 `#[doc(hidden)] pub mod test_support`，并将 10 个测试二进制整合为唯一入口 `tests/integration.rs`；全 crate 零 `mod.rs`、零 `#[path]`、零 `src/` 内联测试，79 条测试全部通过 |
| `silex-skin` 目录拓扑与测试体系重构 | `silex-skin` | 已验证 | 全面落地 Rust 2024 `foo.rs + foo/` 规范，收敛为 6 域严格单向 DAG（`error` / `texture` / `model` / `anim` / `raster` / `snapshot`），重组 `model/{types,geometry,voxel,player}.rs`、`anim/{state,motion,sub_idle,player}.rs`、`raster/{camera,backdrop,framebuffer,triangle,scanline,resolve,pipeline}.rs`，测试整合为单入口 `tests/integration.rs` + `integration/{fixtures,texture,model,anim,raster,snapshot}.rs`；全 crate `src/` 与 `tests/` 零 `mod.rs`、零内联测试，并已纳入 `just anti-decay` 零 `mod.rs` 门禁 |
| 3D 衣柜外观工作台、盔甲纹饰预览与皮肤变体自动探测 | `silex-skin` / `silex-core` / `silex-app` | 已验证 | `silex-skin` 新增 4 槽位盔甲几何分层（零 Z-fighting）、CPU 皮革染色与纹饰调色板合成、附魔流光光栅叠加及 Slim/Classic 像素自动探测；`silex-core` 新增本地 1.20+ `.jar` 盔甲资产按需提取缓存与皮肤盔甲穿搭持久化；`silex-app` 落地左侧滑入聚焦外观工作台（2×3 核心材质二次点击脱下、16 色皮革染色、6×3 纹饰与上方弹簧名称气泡、6+5 纹饰材料、流光帧率解耦及一键重置） |
