# 架构设计

## 总体分层

`SilexLauncher` 采用 4-Crate 单向无环 Workspace，将纯 Rust 核心引擎、内容生态引擎、3D 皮肤软光栅渲染引擎与桌面 UI 宿主严格解耦（精确 Crate 禁令与模块 DAG 白名单以 [xtask/src/rules.rs](../../xtask/src/rules.rs) 为单一事实源，由 `just arch-check` 静态强制守护）：

```text
crates/silex-app     (GPUI + gpui-kit + rust-i18n v4 + mimalloc + 内置 TokioRuntime 桥接)
        |
        +---> crates/silex-content (内容生态引擎：CAS 硬链接库 / 远程缓存 v3 / mcmod / Modrinth / .mrpack)
        |             |
        +---> crates/silex-skin    (纯 Rust CPU 3D 皮肤软光栅引擎：零工作区依赖、零 GPUI、零异步)
        |             ^
        v             |
crates/silex-core    (纯 Rust 核心引擎：零 GPUI、零 SQLite，#![forbid(unsafe_code)])
        |
        +---> mc-authkit (认证协议库)
```

全仓统一采用 Rust `edition = "2024"` 的 `foo.rs + foo/` 模块布局（零 `mod.rs`），生产源码与测试物理分离（白盒单测置于 `crates/<crate>/tests/unit/`，集成测试统一收敛于各 crate 单入口 `tests/integration.rs`）。

## 各 Crate 分层意图与职责边界

### `crates/silex-core`（核心引擎）

`#![forbid(unsafe_code)]`，零 GPUI、零 SQLite，聚焦平台能力与 Minecraft 核心域，内部按 5 层单向 DAG 组织：

- **Layer 0 原语**：`error`（强类型 `CoreError`，不含面向用户的自然语言）、`sys`（原子写盘、安全 ID 校验、内存探测、编码容错与 `LogSanitizer` 统一脱敏）。
- **Layer 1 基础设施**：`net`（代理/镜像策略、共享 HTTP 客户端、并发校验下载器）、`java`（跨平台探测、版本匹配与托管运行时下载）、`config`（配置持久化、损坏自愈与统一目录布局）。
- **Layer 2 领域模型与协议**：`auth`（账号索引、OS Keyring 凭据抽象与认证编排）、`skin`（皮肤库、盔甲资产提取与远端同步）、`minecraft`（清单、版本元数据与 `inheritsFrom` 继承链、规则引擎、natives 安全解压与共享库安装）。
- **Layer 3 领域服务**：`instance`（独立实例仓 CRUD、并发锁、原版安装编排与单人存档 NBT 解析）、`loader`（Fabric / Forge / NeoForge / OptiFine 安装器与受控 Processor 执行）。
- **Layer 4 启动编排**：`launch`（环境准备、参数模板与 QuickPlay、`authlib-injector` 注入、离线本地回环皮肤服务与子进程托管）。
- **独立域**：`updater`（GitHub Releases 自更新与原子替换，仅依赖 `config / net / sys / error`）。

### `crates/silex-content`（内容生态引擎）

`#![forbid(unsafe_code)]`，仅单向依赖 `silex-core`，零 UI 依赖，按 5 域组织：

- `store`：全局内容寻址资源库（CAS）、同盘硬链接与跨卷降级、本地模组/资源包元数据解析、SQLite 索引及实例资源编排与快照。
- `cache`：远程资源缓存 v3（SQLite WAL 读写分离、自适应 Raw Deflate 压缩、分类隔离配额与滞后淘汰、128x128 静态/动图图标转码与 HTTP 304 复用）。
- `modrinth`：Modrinth v2 强类型客户端（含多源对冲）、前置依赖解析与写时复制更新。
- `mcmod`：MCMOD 百科离线紧凑索引检索与跳转 URL 构造。
- `modpack`：`.mrpack` 整合包安全解压、多源并发导入与瘦身导出。

### `crates/silex-skin`（3D 皮肤软光栅渲染引擎）

`#![forbid(unsafe_code)]`，零工作区依赖、零 GPUI/异步/网络/SQLite 依赖，按 6 域单向组织（`error -> texture -> model -> anim -> raster -> snapshot`）。根 `Cargo.toml` 在 `dev` 与 `release` profile 下均对其单独启用 `opt-level = 3`，保证开发期与发布期实时渲染帧率。

### `crates/silex-app`（GPUI 桌面宿主）

仅经 `gpui-kit` 消费 GPUI，禁止直连 `rusqlite`、`mc-authkit`、`winreg`；除 `shell/tray_windows.rs` 外全 crate 禁止 `unsafe`。内部按 5 层单向 DAG 与 8 业务垂直切片组织：

- **L0 `infra`**：内存归还、资源包、`client_id` 注入、7 语种 i18n、共享 HTTP 构造与 `TokioRuntime` 桥接。
- **L1 `ui`**：主题 Token、8 强调色、窗口背景材质、无业务通用积木、弹簧顶栏与 `SkinViewport` 3D 视口。
- **L2 `app`**：全局服务、共享下载队列、路由与依赖倒置钩子契约（避免下层反向依赖 `features`）、Toast 栈与启动期维护。
- **L3 `features`**：8 个业务切片按 3 层单向 DAG 分层——底层基础域（`accounts`、`instances`）<- 中层能力域（`community`、`session`、`wardrobe`）<- 上层聚合域（`home`、`settings`、`downloads`）。
- **L4 `shell`**：确定顺序的 `Global` Store 启动装配、主窗口路由壳层、一体化顶栏、窗口控制与系统托盘。

## GPUI <-> Tokio 桥接契约

1. **内置运行时**：应用启动时创建多线程 `tokio::runtime::Runtime`，封装为 `TokioRuntime` 注册进 GPUI `Global`（位于 `silex-app/src/infra/runtime.rs`）。
2. **生命周期对齐**：`TokioRuntime::spawn(cx, future)` 将 Future 派发到 Tokio 线程池，并在 GPUI `background_spawn` 中 `.await` 其 `JoinHandle`；通过 Drop Guard 保证 GPUI `Task` 被取消或丢弃时立即调用 `JoinHandle::abort()`。
3. **高频流节流**：下载进度、子进程实时日志等高频事件经有界异步通道推送，在桥接层按 50–100 ms 时间片（当前默认 60 ms）批量聚合后再触发 `cx.notify()`，防止渲染风暴。
4. **有序退出**：进程退出时显式执行带超时的 `shutdown_timeout`，防止后台残留任务阻塞退出。

## 核心架构不变量

1. **纯核心无 UI 污染**：`silex-core`、`silex-content`、`silex-skin` 永不引入 GPUI 或 UI 依赖，且保持 Windows / macOS / Linux 三平台可编译。
2. **异步非阻塞与同步 I/O 围栏**：`async` 上下文严禁同步阻塞文件系统或 SQLite 调用；`silex-app` 仅允许在 `xtask` 白名单内调用 `std::fs`，其余 I/O 一律下沉核心库或在阻塞线程池执行。
3. **凭据与脱敏红线**：`silex-core` 零硬编码 `client_id`；全部令牌仅经 `CredentialVault` 存入 OS Keyring；日志、错误回显、启动命令预览与子进程采流必须全部经过 `LogSanitizer`。
4. **单一真相与静态门禁**：所有依赖边界、目录卫生、i18n 键一致性、`.detach()` 预算与文档链接完整性均由 `xtask` 静态守护，不依赖人工记忆。
