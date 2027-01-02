# 已知坑点与避坑清单

本文件记录已证实的 GPUI、Windows 平台、Minecraft 协议与安全坑点，避免在迭代中反复踩坑。

## 1. `gpui-kit` 与第三方 `gpui-tokio-bridge` 版本冲突

`gpui-kit` 锁定 `gpui = "=0.3.0"`，社区 `gpui-tokio-bridge` 依赖旧版 `gpui` 会引发双份类型冲突。本项目在 `crates/silex-app/src/infra/runtime.rs` 直接基于 `gpui_kit::*` 维护极简 `TokioRuntime` 桥接。

## 2. 统一通过 `gpui_kit` 门面消费 GPUI 与图标资源（`Assets` vs `AllAssets`）

不要在 `silex-app/Cargo.toml` 中额外声明独立的 `gpui` 依赖。需要注意：**`gpui_kit::assets::Assets` 仅内嵌约 101 个默认组件图标**，若页面使用完整 Lucide 目录中的其他图标，运行时会刷屏 `could not find asset at path "icons/..."`。因此 `silex-app` 在 `src/infra/assets.rs` 定义 `SilexAssets` 组合自定义 SVG 并委托 `gpui_kit::assets::AllAssets`，且在初始化窗口前调用 `.with_assets(SilexAssets)` 与 `gpui_kit::init(cx)`。

Windows Debug 构建下若系统未安装「图形工具」，D3D11 调试层启动时会打印单次 `0x887A002D`（`DXGI_ERROR_SDK_COMPONENT_MISSING`）并自动回退正常设备，属 Debug 正常行为，Release 不触发。

## 3. GPUI 高频异步流严禁逐条 `cx.notify()`

下载进度或游戏实时日志若逐条触发 `cx.notify()`，会导致主线程重绘风暴。必须由桥接层按 50–100 ms 时间片（默认 60 ms）批量聚合状态后再通知视图刷新。

## 4. Windows 下 `javaw.exe` 丢失标准输出与 GBK 乱码

Windows 直接启动 `javaw.exe` 可能导致部分 JVM 早期异常无法写入捕获管道；老版本 MC 在中文 Windows 下可能输出 GBK 日志。启动器统一优先使用 `java.exe` + `CREATE_NO_WINDOW`（`0x0800_0000`），并在行读取器中实现 UTF-8 优先、GBK/GB18030 回退解码。

## 5. BMCLAPI 请求规范与失败回退

BMCLAPI 对缺失或伪造 `User-Agent` 及极端高并发会触发限流（HTTP 429/403）。下载客户端必须发送规范 `User-Agent: SilexLauncher/<version>`，限制默认并发数，并在 404/429/5xx/校验失败时自动回退至官方源。

## 6. `mc-authkit` 协议前置避坑

微软自定义 Azure App `RpsTicket` 的 `d=` 前缀、XSTS HTTP 401 `XErr` 解析、ALI 相对路径重定向与 `prefetched` 原文 Base64 编码等细节已由 `mc-authkit` 统一封装，不在启动器内重复实现。

## 7. Debug 模式下的 GPUI 与 3D 软光栅帧率

全 Debug 编译下 `gpui-kit` 及其图形依赖未优化会导致窗口明显掉帧。根 `Cargo.toml` 必须保留 `[profile.dev.package."*"] opt-level = 2`，并对 `silex-skin` 在 `dev` 与 `release` 下均单独配置 `opt-level = 3`，兼顾增量编译速度与预览流畅度。

## 8. `gpui-kit` 要求 Rust 1.100+ 稳定版

`gpui-macros` 与 `gpui-pre-macros` 使用了在 Rust `1.100` 稳定的 `str::trim_prefix`。使用低于 `1.100` 的工具链编译 `silex-app` 会报 `E0658`；开发环境与 CI 需保持 `rustup update stable`（`>= 1.100`）。

## 9. Windows 凭据管理器单条 2560 字节硬上限

Windows Credential Manager 单条 `CredentialBlob` 存在 2560 字节硬上限，微软 OAuth2 超长令牌极易超限失败。`OsKeyringVault` 将 `access_token`、`refresh_token`、`client_token` 独立分键并按 1024 字节定长采用 v2 分代分片存储；覆写与删除时必须联动清理全部历史分片，防止孤儿凭据残留。

## 10. MC 1.8.9 等老版本严禁向上回退至 Java 17/21

早期 MC 版本（含缺失 `javaVersion` 的旧版清单）强依赖 Java 8 的 `URLClassLoader` 内部实现，在 Java 9+ 下会直接崩溃。因此 Java 8 必须执行严格精确匹配，禁止向上回退；仅 Java > 8 的现代版本允许受控回退至最小兼容高版本。

## 11. `gpui-kit` 桌面交互避坑（IME / 文件选择器 / 多窗口同步）

- **Windows 中文 IME**：仅在使用 `gpui_kit::component::input::Input`（或正确注册 `window.handle_input`）时才启用系统 IME；严禁手写裸 `div` 模拟输入框。
- **原生文件选择器局限**：GPUI `cx.prompt_for_paths` 在 Windows 独立 STA 线程调用 COM `IFileOpenDialog`（不阻塞主线程），但不支持扩展名过滤、文件/文件夹混选与预设初始目录，需配合后置路径校验。
- **多窗口同步**：修改主题必须走 `Theme::change` / `Theme::update`（自动 `cx.refresh_windows()`），切勿直接改 `Theme::global_mut`；切换 `rust-i18n` 语言时必须显式调用 `cx.refresh_windows()` 同步刷新独立日志窗口。

## 12. `rust-i18n` v4 单语言 YAML 文件必须使用 `_version: 1`

按语言拆分的 7 个单语言 YAML 文件若顶部标注 `_version: 2`，会被按“单文件多语言”格式解析，导致 `t!("...")` 运行期回落为原始键名。必须使用 `_version: 1`（或省略），并由单测与 `xtask` 校验。

## 13. Windows 自定义标题栏严禁将交互控件包在 `WindowControlArea::Drag` 内

Windows 下标注 `.window_control_area(WindowControlArea::Drag)` 的区域会上报为 `HTCAPTION`，吞掉鼠标点击转为非客户区拖拽。必须仅把 `Drag` 挂在空白拖拽占位块（`flex_1().h_full()`）上，确保所有按钮与交互控件完全位于 `Drag` 之外。

## 14. Windows NTFS 硬链接只读属性、跨卷刷盘与盘符路径穿越

1. **只读硬链接删除与恢复**：Windows NTFS 硬链接共享 MFT `FILE_ATTRIBUTE_READONLY` 位。删除指向 `blobs/` 的硬链接或整个实例目录前须先临时取消只读属性，删除后立即恢复底层 blob 的只读保护。
2. **只读句柄 `sync_all()` 报错**：Windows 上 `fs::copy` 继承只读属性，对只读句柄调用 `sync_all()` 必然返回 `ERROR_ACCESS_DENIED (os error 5)`。跨卷降级原子复制必须使用 `File::create` 可写句柄配合 `io::copy`、`flush()` 与 `sync_all()` 后再原子重命名。
3. **盘符路径穿越**：Windows 上 `base.join("C:/...")` 或 `base.join("C:foo")` 会忽略 `base`，且 `:` 可触发 NTFS ADS。所有相对路径与单段文件名校验必须仅放行 `Component::Normal(_)` 并拒绝 `:`。
4. **Windows GC 外部硬链接限制**：在 `#![forbid(unsafe_code)]` 下 Windows 无法查询 OS 硬链接数，GC 保护完全依赖 `resources/index.db` 引用记录完整性，执行 GC 前须先完成目标实例索引同步。

## 15. GPUI `cx.listener` 闭包内严禁重入当前实体

`cx.listener(|this, event, window, cx| ...)` 执行时已处于当前实体的独占更新上下文内。若在闭包中取 `cx.entity()` 再同步 `read(cx)` / `update(cx, ...)`，会触发重入借用 panic（Release 下 `panic = "abort"` 表现为瞬间闪退 `0xc0000409`）。同步阶段直接读写 `self` 并 `cx.notify()`，异步阶段经 `cx.spawn` + `WeakEntity` 回写。`xtask` 静态门禁已强制拦截 `.listener(...)` 直接作用域内的 `cx.entity()`。
