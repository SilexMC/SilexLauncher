# 版本隔离、Java 探测与启动脱敏规范

## 方案 A 存储布局与完全隔离策略（v0.2）

自 v0.2（ADR-008）起，启动器全面采用**方案 A（独立实例仓 + XMCL 式全局内容寻址资源库）**并默认移除“全局不隔离”模式（源码 `platform/config/{model,isolation}.rs` 暂留单变体 `IsolationPolicy::Isolated` 与 `InstanceIsolationOverride::ForceShared` 以兼容旧配置与接口；默认路径解析还支持 `SILEX_DATA_DIR` 环境变量与便携目录 `Silex`，`$APPIMAGE` 及 macOS `.app` 回退至系统用户目录）：

- **全局共享底座（`<silex_root>/shared/`）**：集中存放标准 Mojang 只读共享资产（`assets/`、`libraries/`、`versions/` 与预留 `runtimes/`），同 MC 版本多实例天然零重复占用。
- **全局内容寻址资源库（`<silex_root>/resources/`）**：
  - `blobs/<sha256[0..2]>/<sha256>`：按 SHA-256 分桶存放模组、资源包、光影包与数据包原始文件，写入采用临时文件 + `sync_all` + 原子重命名 + 只读属性保护；
  - `index.db`：嵌入式 SQLite（`rusqlite` bundled，WAL 模式）持久化三哈希、本地归档元数据、Modrinth 缓存与实例引用关系。
- **独立实例仓（`<silex_root>/instances/<instance_id>/`）**：
  - 所有 Silex 实例的 `--gameDir` 恒定指向 `instances/<instance_id>/`，`natives/` 恒定解压至 `instances/<instance_id>/natives/`；
  - 每个实例以稳定目录 ID 标识，实例元数据原子持久化于 `instance.toml`（显示名、MC 版本、`LoaderSpec`、图标、创建时间、最后游玩时间、累计游玩秒数与单实例覆写设置），修改显示名不动目录；
  - `mods/`、`resourcepacks/`、`shaderpacks/` 优先通过同盘 NTFS / Unix 硬链接挂载全局 `blobs/`（跨卷自动降级为可写句柄原子复制），`saves/`、`config/`、`logs/`、`options.txt` 由实例独占；
  - 历史 PCL / HMCL / 原版 `.minecraft` 目录通过 `ResourceManager::import_external_instance` 一次性迁移导入（独占配置复制 + 资源自动纳管去重）。

## Java 自动探测与匹配

1. **多源探测顺序**：
   - Windows：注册表（`JavaSoft` / `Eclipse Adoptium` / `Azul Systems` / `Microsoft` / `BellSoft` 等）+ 常见安装路径 + `JAVA_HOME` + `PATH`；
   - macOS：`/Library/Java/JavaVirtualMachines` + `JAVA_HOME` + `PATH`；
   - Linux：`/usr/lib/jvm` + `JAVA_HOME` + `PATH`。
2. **版本识别**：优先解析同级 `release` 文件提取 `JAVA_VERSION` 与 `OS_ARCH`（免拉起子进程，快速且安全）；缺失时回退执行 `java -version` 并解析输出。
3. **版本匹配契约**：
   - 缺失 `javaVersion` 字段的旧版 `<version>.json` 默认按 Java 8 处理；
   - **Java 8 严格精确匹配**：要求 Java 8 时仅允许匹配主版本为 `8` 的运行时，禁止向上回退至 Java 17 / 21 等高版本；
   - **现代版本（Java > 8）兼容匹配**：精确匹配目标主版本优先；无精确版本时，受控兼容回退至大于目标主版本的最小兼容高版本；
   - 若无符合契约的可用运行时，返回强类型 `CoreError::JavaVersionMismatch` 提示用户切换或安装对应 Java；启动器同时内置 `platform/java/runtime/`（`adoptium` / `zulu` / `mojang` / `archive` / `scan`），支持托管下载并解压运行时至 `shared/runtimes/`。

## Natives 安全解压规范

启动前解压原生依赖库归档（`natives`）时必须满足以下安全与清理约束：

1. **Zip Slip 路径穿越拦截**：校验归档内每个条目路径，严格拒绝绝对路径、包含 `..` 父目录段或规范化后越界出目标解压目录的条目。
2. **跨平台动态库过滤**：仅提取合法的本地动态库文件（Windows `.dll`、Linux `.so` / `.so.<ver>`、macOS `.dylib` / `.jnilib`），自动忽略 `META-INF` 及无关文件。
3. **清理与复用控制**：支持 `clean_before_extract` 开关——启用时在解压前清空目标 natives 目录以防止历史残留冲突，关闭时允许直接复用已解压的有效文件。

## 版本 `inheritsFrom` 继承链与 Classpath 解析

1. **拍平前置约束**：Fabric / NeoForge / Forge / OptiFine 等子版本 JSON 通过 `inheritsFrom` 继承基础原版元数据。调用 `build_launch_command` 前必须先经 `resolve_version_metadata` 或 `resolve_version_with_loader` 拍平继承链；未拍平（`inherits_from.is_some()`）时直接返回 `CoreError::InvalidMetadata`。
2. **安全防线**：继承链解析强制拦截自引用/环路、超深链（上限 `MAX_INHERITANCE_DEPTH = 8`）与任意非法父版本 ID（拒绝空、`.`、`..`、`/`、`\`、`:`、`\0`）。
3. **合并规则**：`mainClass`、`version_type`、`assetIndex`、`assets`、`javaVersion`、`downloads` 子非空覆盖父；`arguments.{jvm,game}` 父前子后拼接（若仅含老版 `minecraftArguments` 则子覆盖父）；`libraries` 子库置前并按 Maven `group:artifact[:classifier]` 覆盖父库（无条件子库覆盖全部同键父库，带 `rules` 子库仅覆盖同键且 `rules` 相同的父库，避免误删其他平台库）。
4. **共享本体 JAR 引用**：`effective_jar_id()` 优先返回非空 `jar` 字段（合并后默认回退父版本 ID），Classpath 主 JAR 指向 `shared/versions/<jar_id>/<jar_id>.jar`，而 `--version`（`${version_name}`）保持子版本 `id`。

## `authlib-injector` 自动注入与离线本地皮肤服务

使用 Yggdrasil 账号启动时，启动器自动：
1. 校验本地缓存的 `<cache_dir>/authlib-injector.jar`（缺失或摘要校验失败时按镜像策略下载并做 SHA-256 校验）。
2. 在 JVM 参数最前端注入：
   - `-javaagent:<authlib_injector_jar>=<api_url>`
   - `-Dauthlibinjector.yggdrasil.prefetched=<prefetched_base64>`（直接消费 `mc-authkit` 生成的原文 Base64）。

使用绑定了本地皮肤（Classic / Slim）的离线账号启动时，`game/launch/offline_skin.rs` 中的 `OfflineSkinServer` 会在本地回环地址 `127.0.0.1:0` 启动轻量 Yggdrasil 服务，配合 `authlib-injector` 将衣柜皮肤注入游戏进程。

## 子进程托管与 `LogSanitizer` 脱敏

- **Windows 无黑窗完整采流**：`runner/mod.rs` 默认优先使用 `java.exe` 搭配 `CommandExt::creation_flags(0x0800_0000)`（`CREATE_NO_WINDOW`），既不弹黑框，又能完整捕获 JVM 早期报错与游戏 stdout/stderr（避免 `javaw.exe` 丢输出）；`GlobalLaunchConfig::prefer_java_exe` 默认为 `false`；日志通道容量 `DEFAULT_LOG_CHANNEL_CAPACITY = 1024`，退出排空超时 `LOG_DRAIN_TIMEOUT = 5s`。
- **编码容错**：逐行读取子进程输出，优先 UTF-8 解码，遇到 Windows 中文系统老版本 MC 的非 UTF-8 字节流时安全回退 GBK/GB18030 解码，严禁因编码错误中断日志采集。
- **统一脱敏（`LogSanitizer`）**：
  - 精确替换当前会话注册的 `access_token`、`refresh_token`、`client_token`；
  - 规则兜底拦截 `--accessToken <value>`、`Bearer <token>`、标准三段式 JWT（`eyJ...`）以及 JSON 凭据键（`accessToken`、`access_token`、`refresh_token`、`clientToken`）；
  - 启动命令预览、实时日志面板、崩溃日志导出与 `tracing` 诊断输出必须全部经由 `LogSanitizer` 过滤。

## 单人世界存档 NBT 解析与 1.20+ QuickPlay 快捷启动

1. **轻量安全 NBT 解析（`silex-core/src/instance/world/`）**：
   - 自动识别 GZip（`0x1f 0x8b`）与未压缩原始 NBT，文件读取前预检 `metadata().len()` 并对文件与解压流均施加 `MAX_LEVEL_DAT_BYTES = 16 MiB` 上限防 OOM 与压缩炸弹；
   - 嵌套深度上限 `MAX_NBT_DEPTH = 64`，节点总数上限 `MAX_NBT_NODES = 250_000`；所有数组/列表分配前校验剩余字节数；显式拒绝 `TAG_List(TAG_End, len > 0)` 零字节元素炸弹；
   - 字符串支持标准 UTF-8 与 Java Modified UTF-8（`0xC0 0x80`、CESU-8 代理对），异常字节安全降级为替换字符；
   - 扫描 `saves/` 时容错跳过缺失或损坏 `level.dat` 的目录，按 `last_played_ms` 降序、`level_name` 升序、`folder_name` 升序排列。
2. **1.20+ QuickPlay Singleplayer（`--quickPlaySingleplayer`）**：
   - `LaunchOptions::quick_play_singleplayer` 支持指定目标单人存档目录名，经 `validate_world_folder` 校验（拒绝空值、纯空白、控制字符、`..`、`/`、`\`、`\0` 并强制单段 `Component::Normal`）；
   - 通过 `VersionMetadata::supports_quick_play()` / `version_supports_quick_play()` 校验版本兼容性（`1.20+`、`26.1+` 与 `23w14a+` 快照，或元数据显式声明 `is_quick_play_singleplayer` / `${quickPlaySingleplayer}`）；老版本拒绝并报错；
   - 若元数据规则已展开 `--quickPlaySingleplayer`，绝不重复追加；若自定义 1.20+ JSON 缺失该规则块，则自动兜底追加 `["--quickPlaySingleplayer", world_folder]`。
