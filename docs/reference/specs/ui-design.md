# UI 设计规范与 `gpui-kit` 技术探针基线

本规范定义 `silex-app` 的原创视觉体系（**燧石极简 / Flint & Slate**）、布局骨架、交互契约与 `gpui-kit 1.0` 技术边界，作为桌面端实现的单一事实源。

## 1. 视觉风格与 Design Token 基线

SilexLauncher 采用 100% 原创的**深黑曜石板岩 + 天蓝（默认）/ 多强调色**现代桌面美学，并融合国内玩家高频实用交互（版本隔离前置、三段式内存条、快捷文件夹入口与分色内联提示）。

| 维度 | 暗色主题（默认） | 亮色主题 | 说明 |
| --- | --- | --- | --- |
| 窗口与画布底色 | `#0F1117` / `#13161F`（顶栏 `#10131A`） | `#F1F4F8` / `#F6F8FB`（顶栏 `#FFFFFF`） | 带微冷矿石质感的深板岩底色；支持 `WindowBackdropMode::{Opaque, Blurred, Mica, MicaAlt}` 与 `0.20..=0.95` 不透明度调节（`ThemeTokens::with_backdrop()`） |
| 卡片与交互表面 | `#181C26`（抬升 `#1E2330` / 悬停 `#222836`） | `#FFFFFF`（悬停 `#F8FAFC`） | 清晰表面层级 + `1px` 细腻微描边与柔和阴影 |
| 文本阶梯 | 强 `#F8FAFC` / 主 `#E2E8F0` / 次 `#94A3B8` / 弱 `#64748B` | 强 `#0F172A` / 主 `#1E293B` / 次 `#475569` | 高对比可读，避免纯黑刺眼 |
| 强调色与状态色 | 默认天蓝 `AccentId::Sky` `#0EA5E9`（悬停 `#0284C7` / 按压 `#0369A1`） | 同左；内置含 `Teal`（`#14B8A6`）在内的 8 色板 | 成功 `#34D399`、警告 `#FBBF24`、危险 `#F87171` |

- **圆角阶梯**：小元件与像素图标 `6px` / 按钮与输入框 `8px` / 通用卡片与窗口 `12px` / 主启动舞台大卡与弹窗 `14px` / 导航与徽章胶囊 `999px`。
- **尺度与排版**：窗口默认目标尺寸 `960 x 640`（最小 `820 x 540`），并按主显示器逻辑可见工作区（扣除 DPI 缩放与任务栏）自动等比收缩至舒适占比（上限约 `72% x 74%`），避免在 1080p 高缩放屏上显得过大；顶部一体化导航栏高 `56px`；紧凑表单控件高 `34px`；设置卡片流限宽 `840px`。正文字体使用系统 UI 字体（Windows 为 `Microsoft YaHei UI`），日志与诊断使用等宽字体（`cx.theme().mono_font_family`，默认 `Consolas` / `Cascadia Mono`）；像素头像与方块图标保持锐利像素边缘（NearestNeighbor）。
- **动效与 3D 视口**：内置 `components/motion.rs`、`top_nav/spring_layout.rs` 与 `gpui_kit::base::Spring` 实现的弹簧胶囊轨迹、手风琴展开与入场动效；衣柜页接入纯 Rust 软光栅渲染库 `silex-skin` 与后台线程驱动的 `SkinViewport`（支持拖拽旋转与惯性）。
- **国际化与文案克制原则**：界面通过 `rust-i18n` v4 支持 7 种语言（`zh-CN`、`zh-TW`、`en-US`、`ja-JP`、`ru-RU`、`es-ES`、`pt-BR`），卡片与提示坚持极简短语和状态标签，不在常规界面堆砌底层工程术语。

## 2. 窗口壳层与页面信息架构

- **顶部一体化胶囊标题导航栏（`56px`）**：无传统厚重系统顶栏；左侧放置几何燧石徽标与 `Silex` 标识；通过 `justify_between` 使分段胶囊导航在左右两组控件之间**视觉等距居中**（4 项纯净二字标签：**主页 / 实例 / 下载 / 设置**，严禁在导航胶囊上弹出角标或提示）；右侧放置独立日志窗快捷按钮（游戏运行中带绿点）、当前玩家像素头像胶囊（点击弹出轻量账号浮层小菜单，彻底取消独立账号管理全屏页）与极简窗口三键。
- **首页（极简双岛启动台）**：
  - **左 62% 纯净启动岛台**：不重复展示账号信息与底层工程状态；顶部仅保留版本号徽章及快捷目录/实例设置入口；中央大留白聚焦像素方块图标、实例名称与极简一行摘要；底部居中放置高辨识度“启动游戏”主按钮（启动态原地展开简洁进度条、日志与强杀按钮，零垂直跳动）。
  - **右 38% 快捷切卡与右下角「灵动状态岛」**：上部为最近实例垂直切卡列表与“安装新版本”快捷入口；右下角为可轮替的**灵动状态岛**（鼠标悬停滚轮切换卡片，带迷你胶囊指示点）：平时展示实时内存占用（点击直达当前实例内存详情），存在下载或后台任务时自动加入实时进度卡片（展示版本号、百分比与速率，点击直达下载任务详情），兼顾视觉平衡与高频信息触达。
- **业务子页**：
  - **下载页（PCL 风格极简左栏 + 版本安装配置 / 社区资源检索与详情）**：左侧窄栏（`192px`）严格保留 6 项——`Minecraft` 以及 `社区资源` 分组下的 `模组 / 整合包 / 数据包 / 资源包 / 光影包`；右侧 `Minecraft` 页采用「最新版本」卡片 + 可折叠分类卡片（正式版 / 预览版 / 远古版 / 愚人节版），点选具体版本后进入「安装配置页」（返回键 + 实例名输入框 + 加载器组件行 + 底部居中「开始下载」胶囊主钮）；社区资源页已接入 `silex-content::modrinth` 真实 API，支持顶部搜索卡、两行筛选卡、分页列表与资源详情页（摘要与快捷胶囊、版本/加载器筛选、前置依赖检查及目标实例/存档选择器）；点击首页右下角灵动状态岛可直达下载任务详情。
  - **实例页（正方形磁贴网格 + 实例详情四标签）**：顶部仅保留标题、紧凑小搜索框与排序按钮（默认按「最后游玩时间」排序）；下方采用纯 Flexbox 自动折行的正方形实例卡片，点击进入详情页（「内容 / 世界 / 设置 / 导出」四标签，含导入面板 `import_panel/`、导出表单 `export_tab/` 与单实例设置）。
  - **衣柜页（`NavRoute::Wardrobe`）**：由账号浮层 `acct-pop-wardrobe` 进入，`features/wardrobe/` 集成 `SkinViewport` 3D 实时预览、皮肤库（支持自动探测 Classic/Slim 变体）、动作切换、离线账号本地皮肤持久化绑定，以及左侧滑入聚焦「外观」工作台（模型变体、披风、4 槽位盔甲 2×3 材质、皮革 16 色染色、6×3 纹饰图案与上方弹簧悬停名称气泡、6+5 纹饰材料、附魔流光与穿搭持久化）。
  - **设置页（左侧极简窄栏 + 分组设置卡片流）**：左侧窄栏（`192px`）包含 `通用 / 下载 / 语言 / 性能 / Java / 主题 / 更新 / 关于` **8** 项（`SettingsSection`），新增 `Update`（GitHub Release 检查、下载与替换更新）与 `Java` 托管运行时下载面板（`java_download.rs`）及存储统计/GC（`storage/`）。
  - **账号浮层小菜单（无独立全屏页）**：点击顶栏右上角像素头像触发（宽 `244px`），包含像素头像、玩家名、身份副标题胶囊、`⇄` 切号按钮、一键复制 UUID、`衣柜` 快捷入口、「刷新账号」与「移除当前账号」，原地切换至「切换账号」子视图（含「添加账号」入口）。

## 3. 独立日志窗口与多窗同步契约

v0.1 采用 `gpui_kit::open_window` 实现独立实时脱敏日志窗口，遵循以下生命周期与同步不变量：

1. **单例句柄守卫**：全局状态维护 `Option<AnyWindowHandle>`，点击顶栏终端图标或启动坞“日志窗”时，若窗口已存在则直接 `activate_window()` 聚焦，否则新建窗口；关闭时通过回调清理句柄。
2. **主窗关闭与托盘收纳联动**：Windows 平台下，点击主窗口右上角关闭按钮或触发系统关闭请求时默认调用 `tray::hide_to_tray` 收纳至系统托盘（销毁窗口释放 GPU/内存资源，不退出进程），真正退出通过托盘右键菜单「退出」执行 `cx.quit()`；非 Windows 平台关闭主窗口仍直接执行 `cx.quit()`，避免孤儿日志窗口残留进程。
3. **跨窗共享状态**：主窗口与独立日志窗口共同观察同一 `Entity<LogStore>`（仅消费 `LogSanitizer` 脱敏流，内置 5,000 行环形缓冲区与 60 ms 节流批量合流）；日志窗口内建级别过滤（INFO/WARN/ERROR）、关键词搜索、自动滚底开关、一键脱敏复制、导出与强杀运行中游戏按钮。
4. **主题与双语同步**：`Theme::change` 与 `Theme::update` 自动调用 `cx.refresh_windows()` 刷新全部窗口；`rust-i18n` 语言热切换时必须显式调用 `cx.refresh_windows()` 同步刷新独立日志窗口。窗口内 Toast 投递到当前窗口各自的 `base::Root`。

## 4. `gpui-kit 1.0` 四项技术探针（Spike）结论

| 探针项 | 原生支持度 | 选型与工程约束 |
| --- | --- | --- |
| **1. Windows 中文 IME 上屏** | 原生支持（`gpui-base` `EntityInputHandler` + `gpui_platform_windows` `WM_IME_COMPOSITION`） | 所有文本输入强制使用 `gpui_kit::component::input::Input`，严禁手写裸 `div` 模拟输入框；实机 QA 需抽检第三方输入法组合中断场景 |
| **2. 5,000 行日志虚拟滚动** | 原生支持（`gpui::list` + `ListState` + `FollowMode::Tail`、`MessageScroller`、`uniform_list`） | 日志终端优先采用 `gpui::list`（`FollowMode::Tail` + `splice`）或 `MessageScroller`，支持长堆栈折行与上翻自动暂停；配合 `state/` 60 ms 批量合流 |
| **3. 原生文件/文件夹选择器** | 原生开箱可用（`cx.prompt_for_paths` / `cx.prompt_for_new_path`，独立 STA 线程调用 Windows COM 对话框，不阻塞主线程） | v0.1 优先零额外依赖使用原生 API + 后置扩展名校验（如选择 Java 时校验文件名）；若后续强需求对话框内扩展名过滤或预设初始目录，再按需局部引入 `rfd` |
| **4. 多窗口状态同步** | 原生支持（`Entity<T>` 归属 `App` 支持跨窗 `cx.observe`；`Global` 支持 `cx.observe_global`） | 按第 3 节单例守卫、主窗联动退出与 `cx.refresh_windows()` 契约落地独立日志窗口 |

## 5. `silex-app` 实现分层

`silex-app` 采用严格 5 层单向无环 DAG（`shell` -> `features` -> `app` -> `ui` -> `infra`）与垂直切片（Feature-Sliced）组织：

- `infra/{allocator,assets,config,i18n,network,runtime}.rs`（含 `runtime/throttle.rs`）：L0 基础设施层，零上层依赖。
- `ui/{theme,widgets,top_nav,skin_viewport}.rs`：L1 视觉系统层（仅依赖 `infra`），对接 `Theme::update(cx, ...)`，集中定义亮/暗双主题语义 Token、8 强调色预设（默认 `AccentId::Sky`）、`WindowBackdropMode`（4 模式）、通用无业务 UI 积木、弹簧胶囊导航与 `SkinViewport` 3D 预览。
- `app/{services,navigation,toast,preferences,maintenance,state,state_actions,widgets}.rs`：L2 应用内核层（仅依赖 `infra` 与 `ui`），承载共享服务、`NavRoute` / `SettingsSection` 与跨层钩子契约、全局 Toast 栈渲染及共享 `render_instance_avatar`。
- `features/{home,session,accounts,wardrobe,settings,downloads,instances,community}.rs`：L3 垂直切片业务域，各自内聚 `store` / `actions` / `view` 与独立 GPUI `Global` Store（`LogStoreGlobal` 等 7 个 Store），并将 `TokioRuntime` 异步编排与纯视图分离。
- `shell/{bootstrap,launcher_shell,header,window_controls,tray,tray_windows}.rs`：L4 桌面壳层，统一在 `bootstrap.rs` 按确定顺序初始化全部 `Global` Store 并注入跨层钩子，托管主窗口、56px 一体化顶栏与原生系统托盘。
- `../DesignPrototype/`（工作区外参考目录）：早期冻结的交互原型基线，仅作历史视觉对照。
