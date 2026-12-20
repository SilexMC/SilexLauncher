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
| 版本清单与元数据 | `piston-meta.mojang.com` / `launchermeta.mojang.com` | `bmclapi2.bangbang93.com` |
| 游戏本体与资源索引 | `piston-data.mojang.com` | `bmclapi2.bangbang93.com` |
| 资源文件（Assets） | `resources.download.minecraft.net` | `bmclapi2.bangbang93.com/assets` |
| 依赖库（Libraries） | `libraries.minecraft.net` | `bmclapi2.bangbang93.com/maven` |
| authlib-injector | `authlib-injector.yushi.moe` | `bmclapi2.bangbang93.com/mirrors/authlib-injector` |

### 内置镜像策略（`MirrorPolicy`）

- **`Auto`（默认）**：优先 BMCLAPI，单文件失败自动回退官方源。
- **`OfficialOnly`**：仅直连官方源。
- **`BmclapiOnly`**：仅使用 BMCLAPI。
- **`Custom`**：用户自定义镜像基址，可选失败回退官方源。

## 完整性校验、原子落盘与网络礼仪

1. **跳过已校验文件**：落盘前先通过 `net::hash::verify_file` 检查目标路径是否存在且长度与 SHA-1（`authlib-injector` 为 SHA-256）匹配，命中直接跳过并发送 `DownloadProgressEvent::Skipped`；若未提供大小与摘要则不跳过。
2. **原子写入**：先流式下载到 `<target>.part` 临时文件并同步增量计算 `StreamingHasher`，`flush` + `sync_data` 并关闭文件句柄后校验大小与摘要，校验通过再原子 `rename` 到最终路径；任何错误或取消立即删除 `.part` 并触发回退重试。
3. **自动回退条件**：连接/读取超时或传输错误、HTTP 404 / 408 / 429 / 5xx、大小不匹配或摘要校验失败，单轮内立即切换下一候选源；若整轮全部候选源均失败且存在可重试错误，则按指数退避（默认初始 200 ms、上限 5 s，默认最多 3 轮）继续重试。
4. **并发与请求头**：`DownloaderConfig` 支持配置最大并发数（默认 32），使用受控 `tokio::sync::Semaphore` 限流；所有 HTTP 请求统一携带规范 `User-Agent: SilexLauncher/<version>`；代理配置（HTTP / SOCKS5）统一注入 `reqwest::Client` 并与 `mc-authkit` 共享。
5. **取消与进度**：单文件与批量下载均接收 `CancellationToken`，取消时立即中止在途请求与流式写盘并清理 `.part`；字节进度通过 `DownloadProgressEvent` 按最小间隔（默认 50 ms）节流回调向上层汇报。
