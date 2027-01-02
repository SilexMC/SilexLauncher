# 3D 皮肤渲染、衣柜与离线皮肤服务规范

本规范定义 `silex-skin` 纯 Rust 软光栅引擎、`silex-core::skin` 持久化与盔甲资产提取、`silex-core::launch::offline_skin` 本地注入服务以及 `silex-app` 衣柜视口的跨模块契约。

## 1. 纯 Rust 软光栅引擎（`silex-skin`）

### 边界与性能不变量

1. **零外部运行时依赖**：`#![forbid(unsafe_code)]`，零工作区依赖，严禁引入 `gpui*`、`tokio*`、`reqwest`、`rusqlite`。
2. **恒定优化编译**：根 `Cargo.toml` 在 `[profile.dev]` 与 `[profile.release]` 下均对 `silex-skin` 单独配置 `opt-level = 3`，确保开发期与发布期 60 fps 预览流畅。
3. **帧缓冲热点约束**：纯前景透明合成路径跳过 `bg_premul`，直出 BGRA 供上层视口零额外拷贝消费。

### 建模与渲染契约

- **皮肤兼容与变体探测**：支持 `64x64`（含自动 3D 外层立体体素化与邻接面剔除）、旧版 `64x32` 兼容与高清皮肤薄壳回退；支持 Classic（4px）与 Slim（3px）骨骼模型及基于手臂像素透明度的自动变体探测。
- **光栅与动画管线**：像素风最近邻采样、Z-Buffer、双 Pass 半透明混合、Flat 光照与 `2x SSAA`；内置平滑骨骼动画播放器（待机呼吸与随机次级小动作）。
- **盔甲与纹饰分层**：支持 4 槽位（头盔/胸甲/护腿/靴子）独立几何分层（防 Z-fighting）、CPU 皮革染色与纹饰调色板合成（含同材质深色调色板）以及附魔流光光栅叠加（流光动画与预览帧率解耦）。
- **离屏快照**：提供带渲染器版本号（`SNAPSHOT_RENDERER_VERSION`）的静态 WebP 快照生成能力，供皮肤库缩略图缓存按版本自动失效重建。

## 2. 皮肤库、盔甲资产与远端同步（`silex-core::skin`）

- **本地皮肤库**：原子持久化皮肤索引、模型变体与盔甲穿搭（`SavedArmorLoadout`）；导入皮肤支持哈希去重与预览 WebP 缓存键校验。
- **盔甲资产按需提取**：从本地已安装的 1.20+ Minecraft 客户端 `.jar` 动态发现并提取盔甲贴图、纹饰灰度遮罩、调色板与物品图标，缓存至 `<cache_dir>/armor_preview/`；索引通过 `ARMOR_CATALOG_SCHEMA_VERSION` 与源 JAR 长度/修改时间指纹校验有效性，结构变更时递增版本号自动重建。
- **远端同步**：统一封装 Mojang Services 与 Yggdrasil 皮肤/披风查询、上传与切换接口，底层复用共享 HTTP 客户端。

## 3. 离线账号本地皮肤注入服务（`silex-core::launch::offline_skin`）

- 当离线账号在衣柜中绑定了本地皮肤与模型变体时，启动链路自动在 `127.0.0.1:0`（系统分配随机空闲端口）拉起轻量本地回环 Yggdrasil 服务（`OfflineSkinServer`），并配合 `authlib-injector` 的 `-javaagent` 参数将本地皮肤与披风纹理注入游戏进程。
- 服务仅监听本地回环接口，生命周期绑定对应游戏会话，游戏退出或启动失败时自动释放。

## 4. 桌面端衣柜视口（`silex-app`）

- `ui/skin_viewport` 在独立后台渲染线程驱动 `silex-skin`，支持拖拽旋转与惯性衰减，严禁在 GPUI 主线程执行软光栅计算。
- `features/wardrobe` 通过账号浮层入口进入，组合皮肤库管理、动作切换、离线账号本地皮肤绑定以及左侧滑入聚焦外观工作台（模型变体、披风、4 槽位材质与二次点击脱下、16 色皮革染色、纹饰图案/材料、附魔流光与一键重置）。
