# 下载引擎、镜像源与加载器规范

## 1. 下载范围与 `MirrorProvider` 域级路由

下载管线覆盖官方版本总清单（`version_manifest_v2.json`）、单版本元数据（`<version>.json`）、`client.jar`、`libraries` / `natives`、`assetIndex` / `assets/objects`、Mod Loader 元数据与安装包、`authlib-injector` 以及社区资源 API/CDN。

通过 `MirrorProvider` trait 按 URL 域精确重写，禁止全局盲目字符串替换：

| 资源类型 | 官方主机 | 镜像路由 |
| --- | --- | --- |
| 版本清单、单版本元数据与 `assetIndex` | `piston-meta.mojang.com` / `launchermeta.mojang.com` | `bmclapi2.bangbang93.com` |
| 游戏客户端本体（`client.jar`） | `piston-data.mojang.com` / `launcher.mojang.com` | `bmclapi2.bangbang93.com` |
| 资源文件（Assets Objects） | `resources.download.minecraft.net` | `bmclapi2.bangbang93.com/assets` |
| 依赖库（Libraries & Natives） | `libraries.minecraft.net` / `maven.fabricmc.net` / `maven.minecraftforge.net` / `files.minecraftforge.net/maven` / `maven.neoforged.net/releases` / `bmclapi2.bangbang93.com/optifine/...` | `bmclapi2.bangbang93.com/maven`（或自定义镜像 `/optifine/...`） |
| Mod Loader 元数据（`LoaderMetadata`） | `meta.fabricmc.net` / `maven.neoforged.net/api` / `files.minecraftforge.net/net/minecraftforge/forge/maven-metadata.json#<mc>` / `bmclapi2.bangbang93.com/optifine/...` | `bmclapi2.bangbang93.com/fabric-meta` / `bmclapi2.bangbang93.com/neoforge/meta/api` / `bmclapi2.bangbang93.com/forge/minecraft/<mc>` / 自定义镜像基址 |
| 社区资源 API（`CommunityApi`） | `api.modrinth.com` | `<mcim_base>/modrinth<path_and_query>`（默认 `https://mod.mcimirror.top`） |
| 社区资源 CDN（`CommunityCdn`） | `cdn.modrinth.com` | `<mcim_base><path_and_query>` |
| `authlib-injector` | `authlib-injector.yushi.moe` | `bmclapi2.bangbang93.com/mirrors/authlib-injector` |

### 内置镜像策略（`MirrorPolicy`）

- **`Auto`（默认）**：优先 BMCLAPI / MCIM，单文件失败自动回退官方源。
- **`OfficialOnly`** / **`BmclapiOnly`**：仅直连官方源 / 仅使用 BMCLAPI。
- **`Custom`**：用户自定义镜像基址，可选失败回退官方源。
- **独立来源覆写**：`DefaultMirrorProvider::from_app_config` 在全局 `policy` 之外支持独立的 `version_list_mode` 与 `community_mode`。

## 2. 完整性校验、原子落盘与网络礼仪

1. **已校验秒跳过**：落盘前通过 `net::hash::verify_file` 校验目标长度与 SHA-1（`authlib-injector` 为 SHA-256），命中直接跳过；未提供大小与摘要时不跳过。
2. **原子写入**：流式下载到 `<target>.<uuid>.part` 并增量计算 `StreamingHasher`，`flush` + `sync_data` 并关闭句柄后校验大小与摘要，通过再原子 `rename`；任何错误或取消立即删除 `.part`。
3. **自动回退与退避**：超时/传输错误、HTTP 404 / 408 / 429 / 5xx、大小或摘要不匹配在单轮内切换下一候选源；整轮均失败且存在可重试错误时按指数退避（默认初始 200 ms、上限 5 s、最多 3 轮）重试。
4. **并发与共享客户端**：`DownloaderConfig` 默认最大并发 `32`（`tokio::sync::Semaphore` 限流）；所有请求携带规范 `User-Agent: SilexLauncher/<version>`；共享 `reqwest::Client`（位于 `silex-core/src/net/client.rs`）默认连接超时 `15s`、读取超时 `30s`、空闲池超时 `90s`、每主机最大空闲连接 `16`、TCP Keep-Alive `60s`，代理配置（HTTP / SOCKS5）与 `mc-authkit` 共享。
5. **取消与节流**：全链路接收 `CancellationToken`，进度事件按最小间隔（默认 50 ms）节流上报。

## 3. 原版安装与安全边界（`VanillaInstaller`）

1. **安装管线**：`version_manifest_v2.json`（支持缓存与离线回退）-> `<version>.json`（SHA-1 校验）-> `assetIndex` 去重 -> 并发下载 `client.jar`、平台过滤后的 `libraries`/`natives` 与 `assets/objects`。
2. **路径安全防线**：远程元数据中的版本 ID、资源索引 ID、Maven 坐标、`natives` classifier 及 `downloads.artifact.path` 均强制拒绝空段、`.`、`..`、`/`、`\`、`:`（Windows 盘符/ADS）与 `\0`；`client.jar` 落盘路径固定使用已校验的入参 `version_id`。
3. **并发去重**：`assets` 按 SHA-1 去重、`libraries` 按目标路径去重，杜绝并发写同一 `.part`。

## 4. Mod Loader 安装与受控 Processor 规范

1. **安装器归档安全**：解析安装器 JAR 时，`install_profile.json` 中 `json`、`data` 与内嵌 `maven/...` 条目均强制校验相对路径，拦截 Zip Slip、绝对路径、盘符冒号与全部控制字符（`char::is_control`）；施加文本 `16 MiB` / 单文件 `128 MiB` / 累计 `512 MiB` 解压上限，远程 Loader 元数据响应体上限 `16 MiB`。
2. **受控 `ProcessorRunner` 契约**（与 OptiFine Patcher 共享 `loader::exec`）：
   - 仅执行客户端处理器（跳过仅含 `server` 的条目）；
   - 变量展开采用单遍 `{KEY}` 替换，杜绝二次展开；支持 `[maven:coord]` 与 `'literal'`；
   - `outputs` 全部存在且 SHA-1 命中时直接跳过；执行成功后逐一复核存在性与 SHA-1；
   - Windows 子进程强制附加 `CREATE_NO_WINDOW`（`0x0800_0000`），禁 stdin，stdout/stderr 经 UTF-8/GB18030 容错解码、4 KiB 行截断与 `LogSanitizer` 脱敏采集，失败返回 `CoreError::ProcessorFailed`。
3. **四大加载器兼容规则**：
   - **Fabric**：通过 Fabric Meta 拉取 profile 原子落盘并并发下载依赖库。
   - **NeoForge**：`1.20.1` 映射 `net/neoforged/forge` 并在列表与安装入口双重拒绝坏版本 `47.1.82`（自动补齐 `1.20.1-` 前缀）；`1.20.2+` 映射 `net/neoforged/neoforge`，按 `<minor>.<patch>.` 筛选；剔除安装包已本地解压的重复依赖。
   - **Forge**：列表兼容 BMCLAPI 数组与官方 `maven-metadata.json`（配合 `#<mc>` fragment）；安装区分现代模式（1.13+ 复用 `ProcessorRunner`）与经典模式（1.12.2 及以下解析 `versionInfo`、提取 universal JAR、过滤 `clientreq: false` 并将旧 HTTP Maven 升级为 HTTPS），剔除已本地解压的重复库。
   - **OptiFine**：无官方直链，默认经 BMCLAPI `/optifine/<mc>` 查询下载（`Custom` 策略可重写）；支持独立补丁模式（提取/下载 `launchwrapper`，无黑窗执行 `optifine.Patcher`，注入 `--tweakClass optifine.OptiFineTweaker`）与 Forge 共存模组模式（落盘至实例 `mods/` 交由 `silex-content` 纳管硬链接）。
4. **统一门面**：`LoaderService` 聚合四大加载器并统一提供 `list_versions` 与 `install`（拒绝 `LoaderKind::Vanilla`）。
