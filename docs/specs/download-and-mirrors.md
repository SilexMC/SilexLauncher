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

1. **跳过已校验文件**：落盘前先检查目标路径是否存在且长度与 SHA1（`authlib-injector` 为 SHA256）匹配，命中直接跳过。
2. **原子写入**：先下载到 `<target>.part` 临时文件，流式计算摘要，校验通过后原子 `rename` 到最终路径；校验失败立即删除 `.part` 并触发回退重试。
3. **自动回退条件**：连接/读取超时、HTTP 404 / 429 / 5xx、或摘要校验失败，自动切换下一候选源重试（最多 3 次，带指数退避）。
4. **并发与请求头**：可配置最大并发数（默认 32），使用受控 `Semaphore` 限流；所有 HTTP 请求统一携带规范 `User-Agent: SilexLauncher/<version>`；代理配置（HTTP / SOCKS5）统一注入 `reqwest::Client` 并与 `mc-authkit` 共享。
5. **取消与进度**：所有下载任务接收 `CancellationToken`，进度事件经节流通道向上层汇报。
