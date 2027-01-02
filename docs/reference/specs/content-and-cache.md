# 内容生态与远程缓存规范

本规范定义 `silex-content` 的全局内容寻址资源库（CAS）、本地元数据解析、远程缓存 v3 治理、Modrinth / MCMOD 生态集成与 `.mrpack` 整合包安全契约。

## 1. 全局 CAS 资源库与硬链接引擎（`store`）

### 存储与索引布局

- **对象仓库**：`<silex_root>/resources/blobs/<sha256[0..2]>/<sha256>`，单遍流式计算 SHA-256 / SHA-512 / SHA-1 三哈希，经临时文件 `sync_all` + 原子重命名落盘后附加只读属性保护，防止实例内误写污染全局对象。
- **嵌入式索引**：`<silex_root>/resources/index.db`（`rusqlite` bundled，零外部 DLL，WAL 模式 + 版本化迁移），持久化三哈希、本地归档元数据、Modrinth 反查关联、实例引用关系与资源快照。

### 硬链接、降级与垃圾回收不变量

1. **同盘硬链接优先，跨卷安全降级**：实例的 `mods/`、`resourcepacks/`、`shaderpacks/` 优先同盘创建硬链接；跨卷降级为可写句柄原子复制（严禁直接 `fs::copy` 只读 blob 后调用 `sync_all()`，详见 [../../guides/pitfalls.md](../../guides/pitfalls.md)）。
2. **只读保护联动**：Windows NTFS 硬链接共享 MFT 只读位。卸载实例内受管硬链接或删除实例前必须先临时解除只读属性，并在解除后立即恢复底层 blob 的只读保护。
3. **自动纳管与启停**：用户手动拖入实例目录的模组/资源包/光影包在扫描同步时自动纳管去重并原地替换为硬链接；启停通过 `.disabled` 后缀原子重命名实现，不改动底层 blob。
4. **GC 安全前提**：在 `#![forbid(unsafe_code)]` 下 Windows 端无法查询 OS 级硬链接计数，GC 保护依赖 `index.db` 引用记录完整性；执行 GC 前必须先同步目标实例索引。

### 本地归档元数据解析

按优先级识别 6 类格式：`fabric.mod.json`、`META-INF/neoforge.mods.toml`、`META-INF/mods.toml`、`mcmod.info`、`pack.mcmeta`（自动区分资源包与数据包）与 `shaders/` 光影包特征。单个描述文件施加 `2 MiB` 读取上限；任何畸形归档、缺字段或损坏 JSON/TOML 一律安全回退至去后缀文件名，严禁 panic。

### 外部游戏目录自动探测与全量迁入

- **只读布局探测（`probe_external_directory`）**：按优先级识别 MultiMC / Prism Launcher（`mmc-pack.json` + `instance.cfg`）、Modrinth App（`profile.json`）、PCL / HMCL 单版本目录（支持 HMCL `patches[]` 与标准/PCL `inheritsFrom` + `libraries` Maven 坐标提取）以及标准 `.minecraft` 根目录（单版本直接返回，多版本返回候选列表并逐项判定独立隔离目录或根目录）；无法识别的目录返回 `ExternalDirProbe::Unrecognized`，绝不猜测创建坏实例。
- **全量迁入与运行环境补全**：默认完整迁入 `saves/`、`config/`、`options.txt`、`servers.dat`、`screenshots/`、`schematics/` 等实例独有文件及合法自定义图标（复制为 `icon.<ext>` 并写入 `instance.toml`），跳过 `logs/`、`crash-reports/`、`natives/`、`webcache*`、`assets/`、`libraries/`、`versions/`、`runtimes/` 与外部启动器元数据文件；`mods/`、`resourcepacks/`、`shaderpacks/`（保留 `.disabled` 状态）自动入库全局 CAS 并硬链接挂载，由应用层队列紧接补全缺失的原版 Minecraft 与对应 Loader 运行环境。

## 2. 远程资源缓存 v3（`cache`）

### 存储与压缩契约

- 缓存库位于独立 SQLite（WAL 模式，文件模式分离只读 `query_only = ON` 连接与写连接，避免高频读阻塞写事务）。
- 读命中不直接写盘更新 `last_accessed_at` / `hit_count`，改由内存哈希表合并后在写操作、淘汰、显式刷盘或 Drop 时批量落盘。
- 复用已有 `flate2` 依赖对 `>= 1024 B` 载荷实施自适应 Raw Deflate 透明压缩（不可压缩自动回退明文，读取损坏自动删除自愈）。
- 写盘单条准入上限 `2 MiB`（压缩后）；超限拒收并删除同键旧值。

### 分类隔离配额与滞后淘汰

| 分类 | 字节配额 | 条数上限 | 硬 TTL | 淘汰优先级 |
| --- | --- | --- | --- | --- |
| `modrinth:project` | `8 MiB` | `2,500` | `30 天` | 低（优先保护） |
| `loader:list` | `2 MiB` | `300` | `14 天` | 低（优先保护） |
| `modrinth:versions` | `14 MiB` | `200` | `14 天` | 中 |
| `modrinth:search` | `6 MiB` | `300` | `7 天` | 高（优先淘汰） |
| `modrinth:hash_miss` | `1 MiB` | `2,000` | `12 小时`（软 TTL `6 小时`） | 高（优先淘汰） |

- 触发淘汰采用 **100% / 85% 滞后高低水位**，防止临界点频繁抖动；排序综合淘汰优先级、访问价值与已安装项目 `pinned` 保活。
- **不存储也不展示模组更新日志（`changelog`）**：Modrinth 版本拉取固定携带 `include_changelog=false` 并在写盘前剥离 `changelog` 字段。
- **图标缓存与悬停零写盘**：图标管线统一转码 `128x128` 静态 WebP 或受预算约束的动图（帧数/体积上限），支持单飞去重与 HTTP 304 复用；社区列表悬停预取仅进入应用层有界内存热槽（250 ms 防抖），绝不直接写盘，仅在用户实际打开详情消费后才单事务落盘。磁盘占用统计必须诚实汇总 `db + wal + shm + images`。

## 3. Modrinth、MCMOD 与 `.mrpack` 安全边界

- **Modrinth v2（`modrinth`）**：支持 5 类资源检索、批量 SHA-512 反查与更新检测、多候选源对冲与 `429`/`5xx` 退避重试，响应体限制 `16 MiB`；安装器支持传递 `required` 依赖解析（防环、菱形去重、跳过已存在）、写时复制更新（不污染共享同一 blob 的其他实例），以及多轮退避重试、HTTP `Range` 断点续传、低速假死检测与排除 404/416 的镜像健康上报。
- **MCMOD（`mcmod`）**：离线紧凑 Arena + Protobuf Varint 解码索引，用于中文译名补充与百科直达链接构造。
- **整合包（`modpack`）**：支持 Silex 原生整合包（`.zip`，含 `silex.pack.json`、兼容 `modrinth.index.json`、可选根目录打包启动器可执行文件与 `tacz/` 枪包目录）与标准 `.mrpack` 两种导出格式；导入全程执行防 Zip Slip / Zip Bomb 校验，自动编排原版与 Fabric / NeoForge / Forge 安装，远程模组下载采用 AIMD 自适应并发、`Range` 断点续传、低速假死保护与“尽力完成 + 失败汇总”策略（单文件失败不取消其余文件，已成功文件持久保留于全局 CAS 供下次秒跳过，且错误摘要保留多候选源诊断）；导出支持按哈希反查 Modrinth 自动瘦身并原子写入归档。
