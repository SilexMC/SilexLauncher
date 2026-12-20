# 版本隔离、Java 探测与启动脱敏规范

## 版本隔离策略（`IsolationPolicy`）

公共大体积资产始终在 `.minecraft` 根目录下全局共享，避免重复占用磁盘；运行时工作目录（`--gameDir`）按三级策略解析：

- **`Isolated`（全局默认）**：每个版本使用 `<mc_root>/versions/<version_id>/` 作为 `--gameDir`，独立存放 `saves`、`mods`、`config`、`resourcepacks`、`shaderpacks`、`options.txt`、`logs`。
- **`Shared`（全局不隔离）**：直接使用 `<mc_root>` 作为 `--gameDir`。
- **单版本覆写**：版本目录内的轻量化实例元数据（`silex-instance.toml`）可独立覆写全局策略、Java 路径、内存上下限与自定义 JVM 参数。
- **既有目录兼容**：不改动标准 `.minecraft` 目录结构，可直接导入 PCL2 / HMCL 已有游戏目录。

## Java 自动探测与匹配

1. **多源探测顺序**：
   - Windows：注册表（`JavaSoft` / `Eclipse Adoptium` / `Azul Systems` / `Microsoft` / `BellSoft` 等）+ 常见安装路径 + `JAVA_HOME` + `PATH`；
   - macOS：`/Library/Java/JavaVirtualMachines` + `JAVA_HOME` + `PATH`；
   - Linux：`/usr/lib/jvm` + `JAVA_HOME` + `PATH`。
2. **版本识别**：优先解析同级 `release` 文件提取 `JAVA_VERSION` 与 `OS_ARCH`（免拉起子进程，快速且安全）；缺失时回退执行 `java -version` 并解析输出。
3. **版本校验**：启动前比对 `<version>.json` 中的 `javaVersion.majorVersion`，不匹配时返回强类型 `CoreError::JavaVersionMismatch` 提示用户切换。

## `authlib-injector` 自动注入

使用 Yggdrasil 账号启动时，启动器自动：
1. 校验本地缓存的 `authlib-injector.jar`（缺失时按镜像策略下载并做 SHA256 校验）。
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
