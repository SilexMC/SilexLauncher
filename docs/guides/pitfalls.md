# 已知坑点与避坑清单

本文件记录已证实的 GPUI、Windows 平台、Minecraft 协议与安全坑点，避免在迭代中反复踩坑。

## 1. `gpui-kit 1.0` 与旧版 `gpui-tokio-bridge` 版本冲突

`gpui-kit 1.0.0` 精确锁定 `gpui = "=0.3.0"`，而 crates.io 上的 `gpui-tokio-bridge 0.1.0` 仍依赖 `gpui = "0.2.2"`，混用会导致双份 `gpui` 类型冲突。因此本项目采用方案 2A，在 `crates/silex-app/src/runtime/mod.rs` 中直接基于 `gpui_kit::*` 维护极简 `TokioRuntime` 桥接。

## 2. 统一通过 `gpui_kit` 门面消费 GPUI 与组件（`Assets` vs `AllAssets`）

`gpui-kit` 通过重导出提供完整 GPUI API（`gpui_kit::*`）以及配套组件与图标资源。不要在 `silex-app/Cargo.toml` 中额外声明独立的 `gpui` 依赖。需要注意：**`gpui_kit::assets::Assets` 仅内嵌 101 个默认组件图标**，若页面使用了完整 Lucide 目录中的其他图标（如 `Hexagon`、`Terminal`、`Box`、`SlidersHorizontal` 等），运行时会持续刷屏 `could not find asset at path "icons/..."`。因此 `silex-app` 在 `src/assets.rs` 中定义 `SilexAssets` 组合自定义 SVG（如原创燧石 Logo）并委托 `gpui_kit::assets::AllAssets`，且在初始化窗口前调用 `.with_assets(assets::SilexAssets)` 与 `gpui_kit::init(cx)`。

另外，Windows Debug 构建下若系统未安装「图形工具（Graphics Tools）」可选功能，D3D11 调试层初始化会在启动时打印单次 `0x887A002D`（`DXGI_ERROR_SDK_COMPONENT_MISSING`）并自动回退正常渲染设备，属 Debug 模式正常行为，Release 构建不触发。

## 3. GPUI 高频异步流严禁逐条 `cx.notify()`

下载引擎的字节进度或游戏启动期每秒数百行的日志若逐条触发 `cx.notify()`，会导致主线程 120 FPS 重绘风暴并拖慢渲染。必须由桥接层按 50–100 ms 时间片批量聚合状态后再通知视图刷新。

## 4. Windows 下 `javaw.exe` 丢失标准输出与 GBK 乱码

在 Windows 上直接启动 `javaw.exe` 可能导致部分 JVM 早期异常无法写入捕获管道；而老版本 Minecraft 在中文 Windows 下可能输出 GBK 编码日志。启动器统一优先使用 `java.exe` + `CREATE_NO_WINDOW`（`0x0800_0000`），并在行读取器中实现 UTF-8 优先、GBK 回退解码。

## 5. BMCLAPI 请求规范与失败回退

BMCLAPI 对缺失或伪造 `User-Agent` 及极端高并发请求会触发限流（HTTP 429/403）。下载客户端必须发送规范的 `User-Agent: SilexLauncher/<version>`，限制默认并发数，并在遇到 404/429/5xx/校验失败时自动回退至 Mojang 官方源。

## 6. `mc-authkit` 协议前置避坑

微软自定义 Azure App `RpsTicket` 的 `d=` 前缀、XSTS HTTP 401 `XErr` 解析、ALI 相对路径重定向与 `prefetched` 原文 Base64 编码等细节已由 `mc-authkit` 处理，完整坑点见 `../MC-AuthKit/docs/pitfalls.md`。

## 7. Debug 模式下的 GPUI 渲染帧率

全 Debug 编译下 `gpui-kit` 及其图形依赖未优化会导致调试窗口明显掉帧。根 `Cargo.toml` 必须保留 `[profile.dev.package."*"] opt-level = 2`，并对软光栅渲染库 `silex-skin` 在 `[profile.dev]` 与 `[profile.release]` 下均单独配置 `opt-level = 3`，在不牺牲其余本仓增量编译速度的前提下保证开发期 UI 与 3D 皮肤预览流畅。

## 8. `gpui-kit 1.0` 要求 Rust 1.100+ 稳定版

`gpui-macros 0.3.0` 与 `gpui-pre-macros 0.3.16` 使用了在 Rust `1.100` 稳定的 `str::trim_prefix`（`trim_prefix_suffix`）。若使用低于 `1.100` 的工具链（如 `1.99.0`）编译 `silex-app` 会报 `E0658`；当前 `rust-toolchain.toml` 跟踪浮动 `channel = "stable"`（根 `Cargo.toml` 未显式声明 `rust-version`），开发环境与 CI 需保持 `rustup update stable`（`>= 1.100`）。

## 9. Windows 凭据管理器单条 2560 字节硬上限

Windows Credential Manager 的单条 `CredentialBlob` 存在 2560 字节硬上限，而微软 OAuth2 的 `access_token` / `refresh_token` 合并存储或单条超长 JWT 极易超限导致写入失败。`OsKeyringVault` 通过将 `access_token`、`refresh_token`、`client_token` 独立分键，并按 1024 字节定长分片（`<record_id>:<field>:meta` + `<record_id>:<field>:<index>`）彻底规避该限制；覆写与删除时必须联动清理全部历史分片，防止孤儿凭据残留。

## 10. MC 1.8.9 等老版本严禁向上回退至 Java 17/21

MC 1.8.9 等早期版本（含缺失 `javaVersion` 字段的旧版清单）强依赖 Java 8 的 `URLClassLoader` 内部实现与反射行为，在 Java 9+ 模块化运行时（如 Java 17/21）下会直接崩溃。因此 Java 版本匹配必须对 Java 8 执行严格精确匹配，禁止向上回退至高版本；仅对 Java > 8 的现代版本允许在无精确匹配时受控回退至最小兼容高版本。

## 11. `gpui-kit 1.0` 桌面交互关键避坑（IME / 文件选择器 / 多窗口同步）

- **Windows 中文 IME**：`gpui-base` 与 `gpui_platform_windows` 已原生实现 `EntityInputHandler` 与 `WM_IME_COMPOSITION`，但仅在使用 `gpui_kit::component::input::Input`（或正确注册 `window.handle_input`）时才会启用系统 IME；严禁手写裸 `div` 监听键盘事件模拟输入框。
- **原生文件选择器局限**：GPUI 的 `cx.prompt_for_paths` 在 Windows 上通过独立 STA 线程调用 COM `IFileOpenDialog`（不阻塞主线程），但不支持扩展名过滤、不支持文件与文件夹混选，也不支持打开对话框预设初始目录；需配合后置路径/扩展名校验或在强需求场景按需引入 `rfd`。
- **多窗口主题与语言同步**：修改主题必须走 `Theme::change` / `Theme::update`（自动同步 `gpui-base` 并调用 `cx.refresh_windows()`），切勿直接修改 `Theme::global_mut` 导致样式漂移；切换 `rust-i18n` 语言时必须显式调用 `cx.refresh_windows()` 才能同步刷新独立日志窗口。

## 12. `rust-i18n` v4 单语言 YAML 文件必须使用 `_version: 1`

`rust-i18n-support 4.x` 在解析 `crates/silex-app/locales/` 下的 7 个单语言 YAML 文件（`zh-CN.yml`、`zh-TW.yml`、`en-US.yml`、`ja-JP.yml`、`ru-RU.yml`、`es-ES.yml`、`pt-BR.yml`）时，若文件顶部标注 `_version: 2`，会按“单文件多语言”格式（`key: { zh-CN: "...", en-US: "..." }`）解析，导致按语言拆分的嵌套字典全部被误解析为语言码，`t!("...")` 在运行期回落为原始键名。按语言分文件存放时必须使用 `_version: 1`（或省略 `_version`），并通过单元测试校验 `t!(...)` 实际译文输出。

## 13. Windows 自定义标题栏严禁将交互控件包在 `WindowControlArea::Drag` 内

在 Windows 平台上，GPUI 会将标注了 `.window_control_area(WindowControlArea::Drag)` 的区域通过 `WM_NCHITTEST` 上报为 `HTCAPTION`。若把该属性直接挂在整个顶栏外层容器上，Windows 会直接把顶栏内所有鼠标点击吞掉转为非客户区拖拽（`WM_NCLBUTTONDOWN`），导致顶栏导航胶囊、日志按钮、账号浮层与窗口控制按钮全部无法触发 `on_click`。必须仅把 `WindowControlArea::Drag` 放在空白拖拽占位块（`flex_1().h_full()`）上，确保所有可点击按钮完全位于 `Drag` 区域之外，且窗口三键直接通过 GPUI `on_click` 响应而非嵌套在 `Drag` 下。

## 14. Windows NTFS 硬链接只读属性、跨卷刷盘与盘符路径穿越

1. **只读硬链接删除与恢复**：Windows NTFS 硬链接共享同一 MFT 记录的 `FILE_ATTRIBUTE_READONLY` 属性。删除实例内指向全局 `blobs/` 的硬链接前需先临时取消只读属性，删除完成后必须立即通过 `unlink_resource(..., Some(blob_path))` 恢复底层 blob 的只读保护；删除整个实例目录前同样需先安全解除全部受管硬链接，避免 `fs::remove_dir_all` 返回 `PermissionDenied`。
2. **只读句柄 `sync_all()` 报错**：Windows 上 `fs::copy` 会继承只读源文件的只读属性，而对 `File::open`（只读句柄）调用 `sync_all()`（底层 Win32 `FlushFileBuffers`）必然返回 `ERROR_ACCESS_DENIED (os error 5)`。跨卷降级原子复制必须使用 `File::create` 可写句柄配合 `io::copy`、`flush()` 与 `sync_all()` 后再原子重命名。
3. **盘符路径穿越**：Windows 上 `base.join("C:/...")` 或 `base.join("C:foo")` 会直接忽略 `base` 基准目录，且 `:` 可触发 NTFS Alternate Data Streams（ADS）。所有实例相对路径与单段文件名校验必须使用 `Path::components()` 仅放行 `Component::Normal(_)` 并明确拒绝包含 `:` 的路径。
4. **Windows GC 外部硬链接限制**：在 `#![forbid(unsafe_code)]` 约束与 Rust 标准库尚未稳定 Windows `number_of_links()` 的前提下，Windows 端 `BlobStore::collect_garbage` 无法查询操作系统级硬链接数，GC 保护完全依赖 `resources/index.db` 的引用记录完整性，执行 GC 前须确保目标实例已完成索引同步。

## 15. GPUI `cx.listener` 闭包内严禁重入当前实体

`cx.listener(|this, event, window, cx| ...)` 回调执行时已处于当前实体的独占更新上下文（`entity.update(...)`）内。若在闭包中调用 `let page = cx.entity();` 并同步传给内部执行 `page.read(cx)` 或 `page.update(cx, ...)` 的函数，GPUI 会立刻触发实体重入借用 panic；在 Release 构建（`panic = "abort"`）下表现为点击按钮瞬间闪退（Windows 异常码 `0xc0000409`）。事件处理与任务入口函数应直接接收 `(&mut Self, &mut Context<Self>)`，同步阶段直接读写 `self` 并调用 `cx.notify()`，异步阶段使用 `cx.spawn(async move |this, cx| ...)` 通过 `WeakEntity` 回写状态。`xtask` 静态门禁已强制拦截 `.listener(...)` 直接作用域内的 `cx.entity()` 调用。
