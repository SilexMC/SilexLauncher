# 版本隔离、Java 探测与启动脱敏规范

## 版本隔离策略（`IsolationPolicy`）

公共大体积资产始终在 `.minecraft` 根目录下全局共享，避免重复占用磁盘；运行时工作目录（`--gameDir`）按三级策略解析：

- **`Isolated`（全局默认）**：每个版本使用 `<mc_root>/versions/<version_id>/` 作为 `--gameDir`，独立存放 `saves`、`mods`、`config`、`resourcepacks`、`shaderpacks`、`options.txt`、`logs`。
- **`Shared`（全局不隔离）**：直接使用 `<mc_root>` 作为 `--gameDir`。
- **单版本覆写（`silex-instance.toml`）**：版本目录内的轻量化实例元数据支持独立覆写全局隔离策略、Java 路径、内存上下限、窗口分辨率与自定义 JVM 参数；写入采用临时文件 + `sync_all` + 原子替换，读取解析时按“单版本覆写优先、未设置项回退全局默认内存/分辨率配置”的规则合并。
- **既有目录兼容**：不改动标准 `.minecraft` 目录结构，可直接导入 PCL2 / HMCL 已有游戏目录，并对损坏或不完整的版本目录具备容错跳过能力。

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
   - 若无符合契约的可用运行时，返回强类型 `CoreError::JavaVersionMismatch` 提示用户切换或安装对应 Java。

## Natives 安全解压规范

启动前解压原生依赖库归档（`natives`）时必须满足以下安全与清理约束：

1. **Zip Slip 路径穿越拦截**：校验归档内每个条目路径，严格拒绝绝对路径、包含 `..` 父目录段或规范化后越界出目标解压目录的条目。
2. **跨平台动态库过滤**：仅提取合法的本地动态库文件（Windows `.dll`、Linux `.so` / `.so.<ver>`、macOS `.dylib` / `.jnilib`），自动忽略 `META-INF` 及无关文件。
3. **清理与复用控制**：支持 `clean_before_extract` 开关——启用时在解压前清空目标 natives 目录以防止历史残留冲突，关闭时允许直接复用已解压的有效文件。

## `authlib-injector` 自动注入

使用 Yggdrasil 账号启动时，启动器自动：
1. 校验本地缓存的 `<cache_dir>/authlib-injector.jar`（缺失或摘要校验失败时按镜像策略下载并做 SHA-256 校验）。
2. 在 JVM 参数最前端注入：
   - `-javaagent:<authlib_injector_jar>=<api_url>`
   - `-Dauthlibinjector.yggdrasil.prefetched=<prefetched_base64>`（直接消费 `mc-authkit` 生成的原文 Base64）。

## 子进程托管与 `LogSanitizer` 脱敏

- **Windows 无黑窗完整采流**：优先使用 `java.exe` 搭配 `CommandExt::creation_flags(0x0800_0000)`（`CREATE_NO_WINDOW`），既不弹黑框，又能完整捕获 JVM 早期报错与游戏 stdout/stderr（避免 `javaw.exe` 丢输出）。
- **编码容错**：逐行读取子进程输出，优先 UTF-8 解码，遇到 Windows 中文系统老版本 MC 的非 UTF-8 字节流时安全回退 GBK/GB18030 解码，严禁因编码错误中断日志采集。
- **统一脱敏（`LogSanitizer`）**：
  - 精确替换当前会话注册的 `access_token`、`refresh_token`、`client_token`；
  - 规则兜底拦截 `--accessToken <value>`、`Bearer <token>` 与标准三段式 JWT（`eyJ...`）；
  - 启动命令预览、实时日志面板、崩溃日志导出与 `tracing` 诊断输出必须全部经由 `LogSanitizer` 过滤。
