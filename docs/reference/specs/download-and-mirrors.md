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
2. **原子写入、HTTP `Range` 断点续传与低速假死保护**：单任务内复用同一个 `<target>.<uuid>.part` 临时文件；首轮直下增量计算 `StreamingHasher`，传输断流或触发低速假死检测（`StallGuard`：默认前 15 s 宽限期、10 s 采样窗口低于 4 KiB/s）时刷盘保留 `.part` 偏移，后续重试自动携带 `Range: bytes=<offset>-` 请求续传（`206` 校验 `Content-Range` 后追加写入、`200` 截断重写、`416` 清理并归零重下）；续传完成后全量复核大小与摘要，校验通过再原子 `rename`；哈希/大小不匹配、最终失败或取消时彻底清理 `.part`。
3. **聪明熔断、自动回退与退避**：
   - 超时/传输错误、低速假死、HTTP 404 / 408 / 416 / 429 / 5xx、大小或摘要不匹配在单轮内切换下一候选源；整轮均失败且存在可重试错误时按指数退避（默认初始 200 ms、上限 5 s、最多 3 轮）重试，每轮重新向 `MirrorProvider` 解析候选源以即时生效健康度状态；远程纯文本抓取（`fetch_text_with_mirror`）同样具备 3 轮指数退避重试。
   - **镜像健康追踪（`MirrorHealthTracker`）**：HTTP 429 限流第 1 次立即冷却 `45s`；普通传输/5xx 失败需连续达到 `3` 次门槛后才触发指数退避冷却（`15s -> 30s -> 60s -> 120s`），避免弱网偶发单次抖动误熔断整个镜像站；HTTP 404 与 416 仅回退不计入主机故障；未冷却源按带滞后防抖的 EMA 延迟感知排序。
4. **AIMD 自适应并发与共享客户端**：批量下载由 `AdaptiveConcurrency` 按 AIMD 拥塞控制动态调节并发（上限为 `DownloaderConfig::max_concurrency`，默认 `32`，下限钳制 `2`；遇拥塞故障在 1 s 防抖窗内乘性减半，连续成功 4 次加性 +1 恢复）；所有请求携带规范 `User-Agent: SilexLauncher/<version>`；共享 `reqwest::Client`（位于 `silex-core/src/net/client.rs`）默认连接超时 `15s`、读取超时 `30s`、空闲池超时 `90s`、每主机最大空闲连接 `16`、TCP Keep-Alive `60s`，代理配置（HTTP / SOCKS5）与 `mc-authkit` 共享。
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
