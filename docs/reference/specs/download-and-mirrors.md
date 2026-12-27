# 下载引擎与镜像源规范

## 下载目标范围（v0.1）

1. 官方版本总清单：`version_manifest_v2.json`。
2. 单版本元数据：`<version>.json`（完整评估 `rules` 中的 `os.name` / `os.arch` / `features`）。
3. 游戏本体 `client.jar`、依赖库 `libraries`、原生库 `natives`、`assetIndex` 与 `assets/objects`。
4. 外置登录组件：`authlib-injector` 最新版本清单与 JAR（用于 Yggdrasil 账号）。

## `MirrorProvider` 镜像源抽象

通过 `MirrorProvider` trait 按 URL 域精确重写，禁止全局盲目字符串替换：

| 资源类型 | 官方主机 | BMCLAPI 镜像路由 |
| --- | --- | --- |
| 版本总清单、单版本元数据与资源索引（`assetIndex`） | `piston-meta.mojang.com` / `launchermeta.mojang.com` | `bmclapi2.bangbang93.com` |
| 游戏客户端本体（`client.jar`） | `piston-data.mojang.com` / `launcher.mojang.com` | `bmclapi2.bangbang93.com` |
| 资源文件（Assets Objects） | `resources.download.minecraft.net` | `bmclapi2.bangbang93.com/assets` |
| 依赖库（Libraries & Natives） | `libraries.minecraft.net` / `maven.fabricmc.net` / `maven.minecraftforge.net` / `files.minecraftforge.net/maven` / `maven.neoforged.net/releases` / `bmclapi2.bangbang93.com/optifine/...`（自定义镜像时重写） | `bmclapi2.bangbang93.com/maven`（或自定义镜像 `/optifine/...`） |
| Mod Loader 元数据（`LoaderMetadata`） | `meta.fabricmc.net` / `maven.neoforged.net/api` / `files.minecraftforge.net/net/minecraftforge/forge/maven-metadata.json#<mc>` / `bmclapi2.bangbang93.com/optifine/...` | `bmclapi2.bangbang93.com/fabric-meta` / `bmclapi2.bangbang93.com/neoforge/meta/api` / `bmclapi2.bangbang93.com/forge/minecraft/<mc>` / 自定义镜像基址 |
| 社区资源 API（`CommunityApi`） | `api.modrinth.com` | `<mcim_base>/modrinth<path_and_query>`（默认 `DEFAULT_MCIM_BASE = https://mod.mcimirror.top`） |
| 社区资源 CDN（`CommunityCdn`） | `cdn.modrinth.com` | `<mcim_base><path_and_query>` |
| authlib-injector | `authlib-injector.yushi.moe` | `bmclapi2.bangbang93.com/mirrors/authlib-injector` |

### 内置镜像策略（`MirrorPolicy`）

- **`Auto`（默认）**：优先 BMCLAPI / MCIM，单文件失败自动回退官方源。
- **`OfficialOnly`**：仅直连官方源。
- **`BmclapiOnly`**：仅使用 BMCLAPI。
- **`Custom`**：用户自定义镜像基址，可选失败回退官方源。
- **独立来源覆写**：`DefaultMirrorProvider::from_app_config(config)` 在 `policy` 之外支持独立的 `version_list_mode: Option<SourceMirrorMode>` 与 `community_mode: Option<SourceMirrorMode>`。

## 完整性校验、原子落盘与网络礼仪

1. **跳过已校验文件**：落盘前先通过 `net::hash::verify_file` 检查目标路径是否存在且长度与 SHA-1（`authlib-injector` 为 SHA-256）匹配，命中直接跳过并发送 `DownloadProgressEvent::Skipped`；若未提供大小与摘要则不跳过。
2. **原子写入**：先流式下载到 `<target>.<uuid>.part` 临时文件并同步增量计算 `StreamingHasher`，`flush` + `sync_data` 并关闭文件句柄后校验大小与摘要，校验通过再原子 `rename` 到最终路径；任何错误或取消立即删除 `.part` 并触发回退重试。
3. **自动回退条件**：连接/读取超时或传输错误、HTTP 404 / 408 / 429 / 5xx、大小不匹配或摘要校验失败，单轮内立即切换下一候选源；若整轮全部候选源均失败且存在可重试错误，则按指数退避（默认初始 200 ms、上限 5 s，默认最多 3 轮）继续重试。
4. **并发与请求头**：`DownloaderConfig` 支持配置最大并发数（默认 32），使用受控 `tokio::sync::Semaphore` 限流；所有 HTTP 请求统一携带规范 `User-Agent: SilexLauncher/<version>`，默认客户端参数（`platform/net/client.rs`）为连接超时 `15s`、读取超时 `30s`、连接池空闲超时 `90s`、每主机最大空闲连接 `16`、TCP Keep-Alive `60s`；代理配置（HTTP / SOCKS5）统一注入 `reqwest::Client` 并与 `mc-authkit` 共享。
5. **取消与进度**：单文件与批量下载均接收 `CancellationToken`，取消时立即中止在途请求与流式写盘并清理 `.part`；字节进度通过 `DownloadProgressEvent` 按最小间隔（默认 50 ms）节流回调向上层汇报。

## 原版下载安装编排（`VanillaInstaller`）与安全约束

1. **编排管线**：`VanillaInstaller::install_version` 依次串联 `version_manifest_v2.json`（支持本地缓存与离线回退）-> `<version>.json`（SHA-1 校验落盘）-> `assetIndex` JSON 下载与去重 -> `client.jar` + 当前平台 `libraries`/`natives` + `assets/objects` 批量并发下载，通过 `InstallEvent` 上报阶段与单文件进度，并返回 `InstallReport` 统计。
2. **元数据路径安全防线**：严禁无校验拼接来自远程 JSON 的路径标识。版本 ID、资源索引 ID、Maven 坐标、旧版 `natives` classifier 以及 `downloads.artifact.path` 均强制拒绝空段、`.`、`..`、`/`、`\`、`:`（Windows 盘符/ADS）与 `\0`；`client.jar` 落盘路径固定使用已校验的入参 `version_id` 而非远程 `metadata.id`。
3. **并发落盘去重**：`AssetIndex::build_download_tasks` 按 SHA-1 去重、`extract_library_download_tasks` 按目标落盘路径去重，杜绝多任务并发写入同一 `.part` 临时文件。

## Mod Loader 安装与受控 Processor 安全规范（v0.2）

1. **安装器归档安全**：解析 NeoForge / Forge 等安装器 JAR 时，`install_profile.json` 中声明的 `json`、`data`（`/data/...`）及内嵌 `maven/...` 条目均强制校验相对路径，严防 Zip Slip、绝对路径、盘符冒号与全部控制字符（`char::is_control`），并施加文本 16 MiB / 单文件 128 MiB / 累计 512 MiB 解压上限；远程 Loader 元数据响应体限制 16 MiB。
2. **受控 `ProcessorRunner` 契约**（与 OptiFine `optifine.Patcher` 共享 `loader::exec`）：
   - 仅执行客户端处理器（跳过仅含 `server` 的条目）；
   - 变量展开采用单遍 `{KEY}` 替换，杜绝替换值自身引发二次展开；支持 `[maven:coord]` 与 `'literal'`；
   - `outputs` 全部存在且 SHA-1 命中时直接跳过执行，避免重复拉起 JVM；执行成功后对 `outputs` 逐一复核存在性与 SHA-1；
   - 子进程在 Windows 下强制附加 `CREATE_NO_WINDOW`（`0x0800_0000`），禁 stdin，stdout/stderr 双流经 UTF-8/GB18030 容错解码、4 KiB 单行截断与 `LogSanitizer` 脱敏采集，失败返回 `CoreError::ProcessorFailed`（仅保留有界脱敏尾部日志）。
3. **NeoForge 兼容规则**：`1.20.1` 映射 `net/neoforged/forge` 并在列表筛选与安装入口双重拒绝坏版本 `47.1.82`（构造下载 URL 时自动补齐缺失的 `1.20.1-` 前缀）；`1.20.2+` 映射 `net/neoforged/neoforge`，按 `<minor>.<patch>.` 前缀筛选兼容版本；安装时剔除已由安装包 `maven/` 本地解压的重复依赖下载任务。
4. **Forge 兼容规则**：版本列表同时兼容 BMCLAPI JSON 数组与官方 `maven-metadata.json` 对象（配合 `#<mc>` fragment 路由）；安装自动区分现代模式（1.13+ 复用 `ProcessorRunner` 执行 `install_profile.json`）与经典模式（1.12.2 及以下解析 `install` + `versionInfo`、校验并提取 universal JAR、过滤 `clientreq: false` 服务端专用库并将 `http://files.minecraftforge.net/maven` 与 `http://maven.minecraftforge.net` 升级为 HTTPS），并剔除已由安装器本地解压的重复库下载任务。
5. **OptiFine 兼容规则**：因无公开官方直链，默认（含 `MirrorPolicy::OfficialOnly`）均通过 BMCLAPI `/optifine/<mc>` 查询与下载（`MirrorPolicy::Custom` 可重写 `/optifine/` 路径至自定义镜像）；支持独立模式（优先单次查找提取内嵌 `launchwrapper-of-<ver>.jar`，否则下载 `net.minecraft:launchwrapper:1.12`，并经受控无黑窗脱敏子进程执行 `optifine.Patcher`，生成的继承元数据通过 `arguments.game` 注入 `--tweakClass optifine.OptiFineTweaker` 以兼容 1.12.2 与 1.13+）与 Forge 共存模组模式（下载至目标实例 `mods/`，不覆盖实例原有 Forge 绑定，交由上层 `silex-content` 自动纳管并硬链接）。
6. **统一门面（`LoaderService`）**：汇总 Fabric / NeoForge / Forge / OptiFine 四大安装器并提供统一 `list_versions` 与 `install` 接口（拒绝 `LoaderKind::Vanilla`），接入 `silex-cli loader list/install`。
