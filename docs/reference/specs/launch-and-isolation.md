# 实例隔离、Java 探测与启动脱敏规范

## 1. 统一根目录布局与完全隔离策略

启动器采用**同盘统一根目录 + 独立实例仓 + 全局 CAS 资源库**布局，默认完全隔离（路径解析支持 `SILEX_DATA_DIR` 环境变量与便携目录 `Silex`，`$APPIMAGE` 及 macOS `.app` 回退至系统用户目录；`config` 保留旧字段兼容以平滑升级历史配置）：

- **全局共享底座（`<silex_root>/shared/`）**：集中存放只读共享资产（`assets/`、`libraries/`、`versions/`、`runtimes/`），同 MC 版本多实例零重复占用。
- **全局内容寻址资源库（`<silex_root>/resources/`）**：`blobs/` 与 `index.db`，详见 [content-and-cache.md](content-and-cache.md)。
- **独立实例仓（`<silex_root>/instances/<instance_id>/`）**：
  - `--gameDir` 恒定指向 `instances/<instance_id>/`，`natives/` 恒定解压至 `instances/<instance_id>/natives/`；
  - 实例元数据原子持久化于 `instance.toml`（显示名、MC 版本、`LoaderSpec`、图标、游玩时间与单实例覆写），修改显示名不动目录；
  - `mods/`、`resourcepacks/`、`shaderpacks/` 优先同盘硬链接全局 `blobs/`，`saves/`、`config/`、`logs/`、`options.txt` 由实例独占；
  - 外部 `.minecraft` / PCL / HMCL 目录通过导入流程迁移（独占配置复制 + 资源自动纳管去重）。

## 2. Java 自动探测、匹配与托管下载

1. **多源探测顺序**：
   - Windows：注册表（`JavaSoft` / `Eclipse Adoptium` / `Azul Systems` / `Microsoft` / `BellSoft` 等）+ 常见目录 + `JAVA_HOME` + `PATH`；
   - macOS：`/Library/Java/JavaVirtualMachines` + `JAVA_HOME` + `PATH`；
   - Linux：`/usr/lib/jvm` + `JAVA_HOME` + `PATH`。
2. **版本识别**：优先解析同级 `release` 文件提取 `JAVA_VERSION` 与 `OS_ARCH`（免拉起子进程）；缺失时回退执行 `java -version`。
3. **版本匹配契约**：
   - 缺失 `javaVersion` 的旧版 `<version>.json` 按 Java 8 处理；
   - **Java 8 严格精确匹配**：禁止向上回退至 Java 17 / 21 等高版本；
   - **现代版本（Java > 8）兼容匹配**：精确匹配优先，缺失时受控回退至大于目标主版本的最小兼容高版本；
   - 无可用运行时时返回强类型 `CoreError::JavaVersionMismatch`；内置 `silex-core/src/java/runtime/` 支持从 Adoptium / Zulu / Mojang 托管下载运行时至 `shared/runtimes/`。

## 3. Natives 安全解压与 `inheritsFrom` 继承链

### Natives 安全解压

1. **Zip Slip 拦截**：严格拒绝绝对路径、含 `..` 父目录段或规范化后越界出目标目录的条目。
2. **动态库过滤**：仅提取合法本地动态库（Windows `.dll`、Linux `.so` / `.so.<ver>`、macOS `.dylib` / `.jnilib`），忽略 `META-INF` 及无关文件。
3. **清理开关**：支持 `clean_before_extract`（启用时清空旧 natives 防残留冲突）。

### `inheritsFrom` 继承链拍平

1. **拍平前置**：调用 `build_launch_command` 前必须先经 `resolve_version_metadata` / `resolve_version_with_loader` 拍平；未拍平时直接返回 `CoreError::InvalidMetadata`。
2. **安全防线**：拦截自引用/环路、超深链（`MAX_INHERITANCE_DEPTH = 8`）与非法父版本 ID。
3. **合并与 Classpath 规则**：标量字段子非空覆盖父；`arguments.{jvm,game}` 父前子后拼接（老版 `minecraftArguments` 子覆盖父）；`libraries` 子库置前并按 Maven `group:artifact[:classifier]` 覆盖父库（带 `rules` 子库仅覆盖同键且 `rules` 相同的父库）；主 JAR 指向 `shared/versions/<effective_jar_id>/<effective_jar_id>.jar`，`--version` 保持子版本 `id`。

## 4. `authlib-injector` 注入与离线本地皮肤服务

- **Yggdrasil 账号**：自动校验本地 `<cache_dir>/authlib-injector.jar`（缺失或摘要不匹配时按镜像策略下载并执行 SHA-256 校验），在 JVM 参数最前端注入 `-javaagent:<jar>=<api_url>` 与 `-Dauthlibinjector.yggdrasil.prefetched=<base64>`。
- **离线绑定皮肤账号**：启动期经 `silex-core/src/launch/offline_skin/` 在 `127.0.0.1:0` 拉起本地回环 Yggdrasil 服务并配合 `authlib-injector` 注入皮肤，详见 [skin-and-wardrobe.md](skin-and-wardrobe.md)。

## 5. 子进程托管与 `LogSanitizer` 脱敏

- **Windows 无黑窗完整采流**：`silex-core/src/launch/runner/` 默认使用 `java.exe` 搭配 `CREATE_NO_WINDOW`（`0x0800_0000`），避免 `javaw.exe` 丢失 JVM 早期报错；日志通道默认容量 `1024`，退出排空超时 `5s`。
- **编码容错**：逐行优先 UTF-8 解码，遇到中文 Windows 老版本 MC 非 UTF-8 输出时安全回退 GBK/GB18030，绝不中断采流。
- **统一脱敏（`LogSanitizer`）**：精确替换当前会话注册的 `access_token`、`refresh_token`、`client_token`，并以规则兜底拦截 `--accessToken <value>`、`Bearer <token>`、三段式 JWT（`eyJ...`）及常见 JSON 凭据键；命令预览、实时日志面板、日志导出与诊断输出必须全链路经过脱敏。

## 6. 世界存档 NBT 解析与 1.20+ QuickPlay

1. **安全 NBT 解析（`silex-core/src/instance/world/`）**：自动识别 GZip 与未压缩 NBT；预检文件长度并对文件与解压流施加 `16 MiB` 上限；嵌套深度上限 `64`、节点数上限 `250,000`；分配前校验剩余字节并拒绝 `TAG_List(TAG_End, len > 0)` 零字节炸弹；支持 UTF-8 与 Java Modified UTF-8；扫描 `saves/` 容错跳过损坏目录并按最后游玩时间降序排列。
2. **QuickPlay Singleplayer**：`quick_play_singleplayer` 经 `validate_world_folder` 严格校验为安全单段目录名；仅对支持 QuickPlay 的版本（`1.20+`、`26.1+`、`23w14a+` 或元数据显式声明）放行；若规则已展开 `--quickPlaySingleplayer` 不重复追加，缺失时自动兜底追加。
