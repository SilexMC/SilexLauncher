# 变更日志（Changelog）

本文件记录 `SilexLauncher` 的所有重要变更。

格式遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，版本号遵循 [语义化版本 2.0.0](https://semver.org/lang/zh-CN/)。
由 [git-cliff](https://git-cliff.org/) 根据 Conventional Commits 提交历史自动生成。

## [1.8.0] - 2027-01-02

### 新增功能

- **settings**: 在通用设置中新增关闭窗口行为与顶栏日志按钮显隐配置 ([be1ea99](https://github.com/SilexMC/SilexLauncher/commit/be1ea99ecda01626da0b85cdcf9ae426426e606d))
- **app**: 实现实例页、衣柜页与详情页外部文件拖放导入 ([fe4ec4c](https://github.com/SilexMC/SilexLauncher/commit/fe4ec4c88a8942cc80c36806d762fec28b98c624))
- **import**: 实现外部游戏目录自动探测、默认全量迁入与运行环境补全 ([8288d95](https://github.com/SilexMC/SilexLauncher/commit/8288d95e0b67da2b910edc3aa1cbe175f05da0aa))
- **modpack**: 新增 Silex 原生整合包导出并优化包含内容清单 ([e1c0193](https://github.com/SilexMC/SilexLauncher/commit/e1c01939568cd260e06677f49296298fce4bc326))
- **wardrobe**: 支持带盔甲与纹饰的离线预览快照并增强半圆弧透视 ([721974f](https://github.com/SilexMC/SilexLauncher/commit/721974f20dd4a317339ee1b0c3085e53b1dc7cc8))
- **wardrobe**: 优化展厅风五槽位景深舞台与自然站姿快照 ([df32403](https://github.com/SilexMC/SilexLauncher/commit/df324037c99179d09dfbf6b2ceeb6365ef3858d5))

### 问题修复

- **app**: 修复外部文件拖入悬停时未触发拖放浮层刷新的问题 ([988563c](https://github.com/SilexMC/SilexLauncher/commit/988563c954dd7352e083bb4af2d861919440b6d3))

### 重构优化

- **settings**: 消除设置页纯配置镜像副本并统一直读全局配置 ([14fc412](https://github.com/SilexMC/SilexLauncher/commit/14fc412137a2c99107b2c0a3ff41133710b506b4))

### 界面与代码风格

- **ui**: 紧凑化实例磁贴与顶栏高度确保两行实例内严格无滚动 ([714e143](https://github.com/SilexMC/SilexLauncher/commit/714e143e5b67d2e4f5fe1dc4ff73f8593509bb03))
- **ui**: 精简实例导入菜单文件选择与主操作按钮文案 ([72a6d08](https://github.com/SilexMC/SilexLauncher/commit/72a6d081b7d07998a4888cebdba19490d865028a))
- **ui**: 调整实例导入菜单居中对齐、顶部留白与纵向舒展比例 ([506fbcd](https://github.com/SilexMC/SilexLauncher/commit/506fbcd866684ec85064d4bce41a7b8ce2ac47ec))
- **ui**: 极简化实例导入浮出菜单并接入双向弹性展开动画 ([914a650](https://github.com/SilexMC/SilexLauncher/commit/914a650a167f8b2078eb578221a0688887abb3d5))
- **ui**: 将实例导入面板改为右上角竖向浮出菜单并精简提示条 ([25abae1](https://github.com/SilexMC/SilexLauncher/commit/25abae139ff2603650828549dc23aab043654e70))
- **wardrobe**: 校准展厅头顶与脚底双透视弧线消除远景浮空感 ([795ce96](https://github.com/SilexMC/SilexLauncher/commit/795ce96936a69d11540f77fdc81ab4608479080b))
- **wardrobe**: 重构展厅 U 型圆弧曲线并改为贴边竖条翻页按钮 ([aa642e3](https://github.com/SilexMC/SilexLauncher/commit/aa642e39f7955afe5cb2946a43f6f8abea3175b8))
- **wardrobe**: 收敛展厅静态放松站姿并优化五槽位圆弧呼吸间距 ([ea3d20f](https://github.com/SilexMC/SilexLauncher/commit/ea3d20fff61749c1de26e2b3aca6defeff94a999))
- **wardrobe**: 调整半圆弧景深轨道并增强展厅自然站姿幅度 ([8a83191](https://github.com/SilexMC/SilexLauncher/commit/8a83191d86fa115f35fe97728c165d43dc0b8399))
- **ui**: 合并更新页版本与状态卡片以扩大更新日志可视空间 ([a3e4083](https://github.com/SilexMC/SilexLauncher/commit/a3e4083362d2d07eba440bbd5bf7e7366a966667))
## [1.7.4] - 2027-01-02

### 问题修复

- **app**: 为删除实例补充防重入守卫与删除中禁用态 ([9eb789f](https://github.com/SilexMC/SilexLauncher/commit/9eb789f08c7282383bc458c7beca86db44855887))
- **app**: 为复制实例补充防重入与加载态并优化同步写盘性能 ([05ce202](https://github.com/SilexMC/SilexLauncher/commit/05ce202c60abba393d3e6c3c93bf0d1bb092dec7))
- **content**: 修复并发安装前置依赖竞态并替换同项目旧版本 ([e1c46b6](https://github.com/SilexMC/SilexLauncher/commit/e1c46b675a34e6e9facf46b09b7c4d9e47a9bb4f))
- **ui**: 为实例内容页与社区下载页补齐入页图标自愈刷新机制 ([f0acfc8](https://github.com/SilexMC/SilexLauncher/commit/f0acfc82dd7a2903950216bc74bfdb61d1589121))
## [1.7.3] - 2027-01-01

### 界面与代码风格

- **ui**: 约束实例导出页严格零滚动并收敛双栏高度 ([52ea687](https://github.com/SilexMC/SilexLauncher/commit/52ea687e3787191408ff8d4223c15ae219b46d0a))
- **ui**: 约束实例设置页严格零滚动并收敛双栏高度 ([70b38da](https://github.com/SilexMC/SilexLauncher/commit/70b38da3f9de5df86da6f4bfe3565a9059b95329))
## [1.7.2] - 2027-01-01

### 问题修复

- **wardrobe**: 异步化盔甲合成与持久化并修正重置披风与预览细节 ([0140160](https://github.com/SilexMC/SilexLauncher/commit/014016013e3d7e6488fe7a16d157498954cc8b9e))
- **auth**: 补齐账号服务异步接口并消除衣柜同步阻塞调用 ([7a4e8bc](https://github.com/SilexMC/SilexLauncher/commit/7a4e8bc5a38e726d1acfe2ac6a4a7ecce87dd6cb))
- **app**: 实现 Windows 单实例互斥与托盘唤醒 ([8a8df0b](https://github.com/SilexMC/SilexLauncher/commit/8a8df0b047c6fc9919a7f1ed4ab4d1bf607bb0c4))
- **app**: 对齐衣柜皮革染色滑移选中环与色球中心 ([52e0731](https://github.com/SilexMC/SilexLauncher/commit/52e0731d05e5b3590863314cb339dfc67bbee228))
- **app**: 修复换肤同步后头像缓存未更新与切号盔甲残留 ([ae9d558](https://github.com/SilexMC/SilexLauncher/commit/ae9d55887a17c6b5dd4bbb3d91e57b51a4861bb2))

### 重构优化

- 拆分衣柜外观面板、盔甲索引扫描与下载器测试模块 ([25631b7](https://github.com/SilexMC/SilexLauncher/commit/25631b75c33ae3726eeb75854fc6a2cfd1a91607))

### 界面与代码风格

- **ui**: 统一衣柜外观顶栏披风按钮并收拢正版多披风下拉菜单 ([7b81ec1](https://github.com/SilexMC/SilexLauncher/commit/7b81ec17e62deae068ab2bd65d7b0c6a89e500e3))
## [1.7.1] - 2027-01-01

### 问题修复

- **app**: 修复设置页按钮在 GPUI 监听器内重入实体导致的闪退 ([118688d](https://github.com/SilexMC/SilexLauncher/commit/118688d5fc85a0de84257d659facd28761bbb028))

### 测试相关

- **app**: 补充设置页更新状态机与任务流转白盒单测 ([ee79a7b](https://github.com/SilexMC/SilexLauncher/commit/ee79a7b82134e11bc0d9c86fb2c957d24c447fc2))
## [1.7.0] - 2026-12-31

### 新增功能

- **app**: 实现衣柜左侧外观工作台、盔甲纹饰试穿与皮肤变体自动探测 ([8191c01](https://github.com/SilexMC/SilexLauncher/commit/8191c01696128e946856d63667e271a496252d73))
- **ui**: 按主显示器逻辑工作区自适应窗口尺寸 ([1300cfb](https://github.com/SilexMC/SilexLauncher/commit/1300cfbde6918e6d2a515f10f708a41a37fb98be))
- **app**: Windows 主窗口关闭默认收纳至系统托盘 ([20160fd](https://github.com/SilexMC/SilexLauncher/commit/20160fd1b674b7311061615965b4c6ff41adcd83))

### 问题修复

- **wardrobe**: 补齐正版令牌自动续期并同步换肤后账号头像与皮肤地址 ([781dcb1](https://github.com/SilexMC/SilexLauncher/commit/781dcb155c4b5b9a4ee235449f5289a0b74d3241))
- **app**: 修复关闭按钮重入借用窗口导致无法收纳至托盘的问题 ([15d46b4](https://github.com/SilexMC/SilexLauncher/commit/15d46b4b538f664d95ba7cf1c9663e2d6b89600f))
- **app**: 修复后台维护与堆回收任务被 AbortOnDrop 立即取消的缺陷 ([3e7026d](https://github.com/SilexMC/SilexLauncher/commit/3e7026d7b340ffaefb3b87c3715f314b3e04a76a))
- **core**: 清理关键副作用路径的静默吞错并补齐日志或错误传播 ([8a0e601](https://github.com/SilexMC/SilexLauncher/commit/8a0e6019536d77ab2871e36728afbe6f561fb1f8))
- **app**: 修复衣柜账号同步竞态并补齐后台任务错误日志 ([2e893b3](https://github.com/SilexMC/SilexLauncher/commit/2e893b35e1018549b05e16a08688e45ea756f510))

### 重构优化

- **app**: 拆分衣柜盔甲网格与状态编排模块 ([9e82676](https://github.com/SilexMC/SilexLauncher/commit/9e82676192c22d835896ab110f16f3785c438240))
- **launch**: 将启动前环境准备下沉至 silex-core 并禁止 silex-app 依赖 winreg ([94e768a](https://github.com/SilexMC/SilexLauncher/commit/94e768abf9b864fe52e564683c419489ad9734c7))
- **core**: 强化 CoreError 强类型变体并消除字符串前缀协议 ([1cbe18b](https://github.com/SilexMC/SilexLauncher/commit/1cbe18b96272829e14eb106763233bf57af87f10))
- **app**: 收敛账号认证状态机、拆分 3D 视口结构并清理薄重导出壳 ([705c687](https://github.com/SilexMC/SilexLauncher/commit/705c6878655a2c6e7a172203e99a20da1a67b725))

### 测试相关

- **app**: 接入 gpui-kit test-support 并补充核心实体无头单测 ([0cd4857](https://github.com/SilexMC/SilexLauncher/commit/0cd485790c296092f618e767b5481aed441681df))

### 杂项维护

- **lint**: 新增 Clippy 防腐化围栏并收敛存量告警 ([9610e7e](https://github.com/SilexMC/SilexLauncher/commit/9610e7e88145daf5e70573a8a61b573a4b2f5ee1))
- **lint**: 收紧 Clippy 6 参数与裸请求禁令并补齐 xtask expect 门禁 ([4f8789b](https://github.com/SilexMC/SilexLauncher/commit/4f8789b99be63acdd2a75266d2a87feb05a96dc7))
## [1.6.0] - 2026-12-30

### 性能优化

- **app**: 消除下载主页设置账号衣柜与启动链路深拷贝 ([5cf476b](https://github.com/SilexMC/SilexLauncher/commit/5cf476bb6aa1872d2b744446a84b252d3b533663))
- **app**: 深度消除社区模块详情依赖与筛选渲染克隆 ([c62af35](https://github.com/SilexMC/SilexLauncher/commit/c62af3542cb9e2cf2aa09b6e035843a2104e0a8d))
- **app**: 深度消除实例管理页与资源抽屉每帧克隆 ([fb3b7b9](https://github.com/SilexMC/SilexLauncher/commit/fb3b7b988956190e62274bb0ef176f03301b409d))
- **app**: 优化实例资源列表与社区详情渲染热路径 ([6ef186f](https://github.com/SilexMC/SilexLauncher/commit/6ef186fe6f814d6880292a81fd378c97a5313947))
- **app**: 贯通社区详情与检索链路 Arc 零拷贝透传 ([5ab614a](https://github.com/SilexMC/SilexLauncher/commit/5ab614ac1dce3e2de1ef2f8213cc014faf122533))

### 重构优化

- **lint**: 清理全仓按值传参、认知复杂度、冗余闭包与无效属性 ([ca45d85](https://github.com/SilexMC/SilexLauncher/commit/ca45d85bbd289c94d7462ae09d88cf91f26f1219))
- **core**: 封装核心请求参数并同步重组设置页状态结构体 ([8ce31a3](https://github.com/SilexMC/SilexLauncher/commit/8ce31a3791fe3975370fdb49d1b098fd6402567c))
- **app**: 重组社区状态、拆解超长函数并清零参数抑制 ([e94283a](https://github.com/SilexMC/SilexLauncher/commit/e94283aceeb7c59c5ad050250650b0da7068ad1c))
- **app**: 重组实例与资源状态结构体并清零参数抑制 ([622b4a0](https://github.com/SilexMC/SilexLauncher/commit/622b4a0c076bd8cb250153b520b5f3593b3a950f))
- **app**: 重组衣柜与下载页状态并清零下载及会话参数抑制 ([ef017a3](https://github.com/SilexMC/SilexLauncher/commit/ef017a317ba136f91a6b032ae39543a0f5921ad7))
- **skin**: 封装皮肤光栅渲染场景参数并同步视口调用 ([dd11b3f](https://github.com/SilexMC/SilexLauncher/commit/dd11b3ffcbceeca24d91e5287073d499bdfa4bd2))
- **app**: 收敛共享内凹输入框与设置页排版原语 ([8d2ee4a](https://github.com/SilexMC/SilexLauncher/commit/8d2ee4aac54ad1f04727ee57aff26c63de0699a1))
- **app**: 消除 features 切片循环依赖并补充无环静态门禁 ([849f66a](https://github.com/SilexMC/SilexLauncher/commit/849f66a9703f836fe43407126da54bc0415feb3f))
- **app**: 清零 allow(dead_code) 并移除 ui 与状态层死代码 ([508a6ae](https://github.com/SilexMC/SilexLauncher/commit/508a6ae8e012cb198ad817729b97b42d26417725))
- **core**: 完成 silex-core 11 域单向 DAG 与目录拓扑重组 ([#14](https://github.com/SilexMC/SilexLauncher/issues/14)) ([ac3ed5b](https://github.com/SilexMC/SilexLauncher/commit/ac3ed5be7b110a993aea275e7716be163abea42e))
- **app**: 完成 silex-app 五层单向 DAG 与垂直切片目录拓扑重构 ([#12](https://github.com/SilexMC/SilexLauncher/issues/12)) ([28218bd](https://github.com/SilexMC/SilexLauncher/commit/28218bdbb97e25c523c56ed70d95f8a2d76d4f61))

### 界面与代码风格

- **ui**: 移除顶栏左上角版本号胶囊 ([03ebe56](https://github.com/SilexMC/SilexLauncher/commit/03ebe5613588bab090d274cdfef829a3ab009cbb))

### 杂项维护

- **lint**: 启用克隆相关 Clippy 门禁并清零全仓告警 ([669a73d](https://github.com/SilexMC/SilexLauncher/commit/669a73d2831ad1bc5d446a0af5f040a4eade41df))
## [1.5.0] - 2026-12-28

### 新增功能

- **app**: 接入 Windows 原生系统托盘并在收纳时销毁主窗口以降低内存占用 ([70efb52](https://github.com/SilexMC/SilexLauncher/commit/70efb52c568efda60bd6ac0ad36917d80eecb51b))

### 问题修复

- **app**: 修复全局资源库复用抽屉列表无法滚轮滑动与缺少滚动条的问题 ([aeff4b7](https://github.com/SilexMC/SilexLauncher/commit/aeff4b768ad70aa59fcc339c95d7a5cce9989c83))
- **instances**: 切回实例详情页时自动恢复内容图标缓存 ([8a8b211](https://github.com/SilexMC/SilexLauncher/commit/8a8b2117dfc0e8e7630a6084c0c119e09a408fad))
- **downloads**: 折叠社区资源列表简介换行并裁剪行容器溢出 ([eb9e60e](https://github.com/SilexMC/SilexLauncher/commit/eb9e60e02c4573de6a35b84b25022eca542e9ef2))
## [1.4.0] - 2026-12-28

### 新增功能

- **app**: 接入更新前前置依赖预检提示、自动快照与一键回滚面板 ([4ecb901](https://github.com/SilexMC/SilexLauncher/commit/4ecb901343f3169b10a5aae37126e64c3b9c0d3d))
- **app**: 接入实例资源保活、哈希负缓存、启动维护与诚实磁盘统计 ([d290947](https://github.com/SilexMC/SilexLauncher/commit/d2909470e0bd19908ab9f06ed2f5d5f798d18b2c))
- **app**: 接入社区悬停内存热槽、L1 缓存、元数据单飞与离线降级 ([fe47a98](https://github.com/SilexMC/SilexLauncher/commit/fe47a98eb410c58a66047001d33b31f35595335b))
- **content**: Modrinth 版本列表源头支持剥离 changelog 并拆分 URL 构造 ([f2fce57](https://github.com/SilexMC/SilexLauncher/commit/f2fce57971b4b23bd8688cc2dcea0ed40da8f929))

### 问题修复

- **launch**: 区分游戏语言同步策略并兼容 1.10 及以前版本语言码大小写 ([e4eaed5](https://github.com/SilexMC/SilexLauncher/commit/e4eaed5afa38af47262fe7f74dc0a881b942ae69))
- **settings**: 渲染更新日志 Markdown 并锁定关于与更新页禁止页面滚动 ([599a948](https://github.com/SilexMC/SilexLauncher/commit/599a948e780e23628a168dcd78cce999836c95be))
## [1.3.0] - 2026-12-28

### 问题修复

- **updater**: 在 GitHub API 触发 403/429 限流时自动降级至网页端端点 ([d4c4a29](https://github.com/SilexMC/SilexLauncher/commit/d4c4a2968d2900d84ce0c40c0c3383c9c2a14431))

### 性能优化

- **app**: 接入 mimalloc 空闲页归还、离页回收调度与 dhat 采样配置 ([cb3aa8b](https://github.com/SilexMC/SilexLauncher/commit/cb3aa8b315f18e89ea475327016f9372abb427fb))
- **app**: 社区列表固定行高视口裁剪与筛选条 MC 版本缓存 ([ce7048b](https://github.com/SilexMC/SilexLauncher/commit/ce7048b7b7a6b5b25c3811e2c6688975b4e1da14))
- **app**: 社区详情页 Arc 化、索引分组缓存与离页状态裁剪 ([1a13c7d](https://github.com/SilexMC/SilexLauncher/commit/1a13c7d1cae6d6df7430c34bef465c950429cd2b))
- **skin**: 跳过纯前景背景缓冲分配并直出 BGRA 消除每帧拷贝 ([9d75bdf](https://github.com/SilexMC/SilexLauncher/commit/9d75bdf0beb26b0b916078df88997d699c53d001))

### 重构优化

- **tests**: 将 src 内测试文件迁至 tests 目录并收紧 AGENTS.md 规范 ([9f0c413](https://github.com/SilexMC/SilexLauncher/commit/9f0c413f02438fd39266c068ad147389d1abe6f4))
- **tests**: 将 7 处内联单元测试外置至 tests 目录 ([82d1f40](https://github.com/SilexMC/SilexLauncher/commit/82d1f40e41c55e8956fb261956c010aa4460552b))
## [1.2.0] - 2026-12-27

### 新增功能

- **app**: 实例内容与资源库优先使用已缓存的 Modrinth 项目图标 ([c7faece](https://github.com/SilexMC/SilexLauncher/commit/c7faece99792eed0fe1ada9bf9fb5550a37f0a55))
- **core**: 新增离线模式本地回环 Yggdrasil 皮肤服务 ([cdc91e4](https://github.com/SilexMC/SilexLauncher/commit/cdc91e454ecb2f4a52e7347b760c607676cb48f3))
- **core**: 支持离线账号持久化绑定本地皮肤与模型变体 ([6a2cbb8](https://github.com/SilexMC/SilexLauncher/commit/6a2cbb8985ca9486a190140f91e96dec9ff32667))
- **legal**: 新增 SignPath 代码签名政策并补充 Mojang 非官方免责声明 ([7d6db1c](https://github.com/SilexMC/SilexLauncher/commit/7d6db1cfb6285912ab518ed9af8568b745c6a5c8))

### 问题修复

- **settings**: 补齐主题、语言、Java 与偏好设置持久化 ([fa5926f](https://github.com/SilexMC/SilexLauncher/commit/fa5926f8c0c6ae6816f712ae46cda0db2c8e61c6))
- **app**: 主页启动舞台与最近实例列表改用统一实例头像渲染以同步自定义图标 ([3a27566](https://github.com/SilexMC/SilexLauncher/commit/3a275666ab66404942b001e67cf6c6c0779e567a))
- **app**: 修复开启毛玻璃或云母材质时误用透明窗口底色导致前景文字与图标消失 ([cbcd091](https://github.com/SilexMC/SilexLauncher/commit/cbcd0916c77f462346c6ee027aeb563d5a35144d))
- **content**: 修复宽松 JSON 模组元数据解析失败与脏索引自动纠偏 ([fca1d31](https://github.com/SilexMC/SilexLauncher/commit/fca1d3134fa6b2a446e2bb90834e2aab44a58462))
- **ci**: 将 cargo-deny 安全公告审计拆分至独立定时工作流 ([34f26ac](https://github.com/SilexMC/SilexLauncher/commit/34f26ac6f00e485060e4bd899da687cf2f642d74))
- **app**: 修复离线账号在皮肤衣柜无法应用皮肤并接入头像与游戏注入 ([77267db](https://github.com/SilexMC/SilexLauncher/commit/77267db311eadabd4c6124ac2ae2b36787cc46de))

### 性能优化

- **app**: 社区资源详情页接入乐观首屏、并发加载、按需依赖、ETag 续期与悬停预取 ([1d4b762](https://github.com/SilexMC/SilexLauncher/commit/1d4b762eccad4a139b6a80d1a9b207c116ddee61))
- **content**: 为 Modrinth 客户端支持对冲竞速、429 即时切源与 ETag 304 条件请求 ([7babbb4](https://github.com/SilexMC/SilexLauncher/commit/7babbb432508b79f466ea5548df452cecb7db644))
- **core**: 升级镜像源路由为熔断冷却与延迟感知排序 ([916d23d](https://github.com/SilexMC/SilexLauncher/commit/916d23d58ad28343d2fcf76fa5d349ea7f33f466))
- **deps**: 为 reqwest 开启 gzip、brotli 压缩与 http2 多路复用 ([e2d71c6](https://github.com/SilexMC/SilexLauncher/commit/e2d71c679c1c5382b84e3e2725051c94cc897be9))

### 界面与代码风格

- **app**: 合并社区资源详情页版本筛选与安装目标实例卡片 ([7d32d8a](https://github.com/SilexMC/SilexLauncher/commit/7d32d8a17b20115d7ca63b336bc0dfb49924f89d))

### 文档更新

- **readme**: 精简开发文档入口并新增特别鸣谢 ([fa049d5](https://github.com/SilexMC/SilexLauncher/commit/fa049d5209ccbbd35ef75985c0993e0de8fa2e1b))
- 同步 1.0.0 源码架构与规范文档并补充开发指南 ([aad74d2](https://github.com/SilexMC/SilexLauncher/commit/aad74d253ce43c0cfcd237cbbc2aba00631355e0))
- **changelog**: 使用 git-cliff 更新 v1.0.0 变更日志 ([5418494](https://github.com/SilexMC/SilexLauncher/commit/541849461bdf0ba42303f7cb15c81bf60e99d74d))
## [1.0.0] - 2026-12-27

### 新增功能

- **i18n**: 新增繁中、俄语、西语、巴葡与日语翻译并扩展多语言架构 ([9009ef7](https://github.com/SilexMC/SilexLauncher/commit/9009ef7081e0237a4cb7ef7905cf8fa9e47b6abc))
- **core**: 适配 Linux AppImage 与 macOS .app 的数据目录解析及自更新逻辑 ([e882a5b](https://github.com/SilexMC/SilexLauncher/commit/e882a5b6499403d4faaa2680bedc31860680e7b1))
- **app**: 为设置页折叠卡片接入弹簧展开动效与箭头旋转 ([66d703a](https://github.com/SilexMC/SilexLauncher/commit/66d703a3791099eb71343a3374c8348203357b3b))
- **downloads**: 社区资源安装接入下载提示、实时进度队列与灵动岛 ([5a425d6](https://github.com/SilexMC/SilexLauncher/commit/5a425d6d8455c3c38a3c1f5f67897a2906de8f1d))
- **content**: 为 Modrinth 与 mrpack 安装器新增实时进度上报 ([beb5f5a](https://github.com/SilexMC/SilexLauncher/commit/beb5f5a31a1e2874c4ba6d29d814f05365e8eb69))
- **app**: 接入托管 Java 下载面板、共享进度队列与缺 Java 引导 ([ed3aee9](https://github.com/SilexMC/SilexLauncher/commit/ed3aee9e8113a736200df520ce3a0ae0e25e0967))
- **core**: 实现托管 Java 运行时多源下载与目录管理 ([57f334c](https://github.com/SilexMC/SilexLauncher/commit/57f334c9043d5fa7babcc37234a5764f410e0927))
- **app**: 接入分源镜像路由、安装后自动选定实例与模组列表展示样式 ([ffc44e7](https://github.com/SilexMC/SilexLauncher/commit/ffc44e710e449257621226241f0d4f9b6b731fcf))
- **settings**: 接线下载设置页全部控件持久化并对齐中英文选项文案 ([6455e65](https://github.com/SilexMC/SilexLauncher/commit/6455e65843cc4e889c172ac6afb6d2987dbc4334))
- **content**: 支持 Modrinth 安装器 CDN 镜像回退与自定义主资源文件名 ([b08eacc](https://github.com/SilexMC/SilexLauncher/commit/b08eaccfa8085af8ea61faf3ea704f922f4d59bd))
- **core**: 新增下载分源镜像路由与社区资源命名及列表样式配置模型 ([93a55dd](https://github.com/SilexMC/SilexLauncher/commit/93a55ddc00d5f5b6768b4da0fcd551195cb28ce9))
- **downloads**: 社区资源列表页支持目标实例联动一键安装与已安装状态检测 ([410f7b0](https://github.com/SilexMC/SilexLauncher/commit/410f7b0179ee874de1cf9f1c738f93486d3afb4b))
- **core**: 切换为可执行文件同级 Silex 目录便携式数据布局 ([57e5e51](https://github.com/SilexMC/SilexLauncher/commit/57e5e51d6b77361eb79bd73ac5a182168d7f0811))
- **settings**: 新增基于 GitHub Releases 的手动检查与自更新页面 ([cd8f040](https://github.com/SilexMC/SilexLauncher/commit/cd8f0404615c04470af3188cc20b192331d65dfc))
- **app**: 为 SkinViewport 接入独立聚光灯缓存层与点击轻跳互动反馈 ([ff1a552](https://github.com/SilexMC/SilexLauncher/commit/ff1a55233dbdf461f1a0432a60a6ddda720e6a2b))
- **skin**: 扩展 8 套待机小动作与防连点点击互动反馈并拆分 anim 模块 ([f825fff](https://github.com/SilexMC/SilexLauncher/commit/f825fff027c4f0e8f1863fd978ae6c43d326143c))
- **app**: 重构 3D 皮肤衣柜全幅影棚轮播舞台并拆分底部控制坞模块 ([eb83691](https://github.com/SilexMC/SilexLauncher/commit/eb83691456cff668d18d012feda971e090b5dbcc))
- **core**: 为皮肤库 SkinStore 新增原地重命名持久化接口 ([8acefec](https://github.com/SilexMC/SilexLauncher/commit/8acefec96e49a954cfcc09fe492bfe189231508e))
- **skin**: 升级 4× RGSS MSAA 边缘抗锯齿并拆分 1× 舞台聚光灯与阴影模块 ([8409ad1](https://github.com/SilexMC/SilexLauncher/commit/8409ad10494c2a5a20270662df3a59dd38eb8519))
- **app**: 新增 3D 皮肤衣柜页面、视口组件、本地导入与账号同步 ([e232b7a](https://github.com/SilexMC/SilexLauncher/commit/e232b7a2477be46fb6dfb526c1878626066125d0))
- **app**: 接入账号皮肤头像缓存并拆分窗口控制与网络模块 ([69c9a7a](https://github.com/SilexMC/SilexLauncher/commit/69c9a7a82c8eff29010081fdda387e27bda83129))
- **core**: 新增皮肤库持久化、离线 WebP 缓存与正版/外置同步接口 ([15e8b7c](https://github.com/SilexMC/SilexLauncher/commit/15e8b7c29972d243dac9c13b042bd2e0d324350f))
- **skin**: 新增纯 Rust CPU 软光栅 3D 皮肤渲染引擎 silex-skin ([d447e8e](https://github.com/SilexMC/SilexLauncher/commit/d447e8effbd05fad0291d82f21752c4012ae9c8f))
- **app**: 为加载器与排序筛选抽屉添加弹性展开与共享弹簧滑块动效 ([2353713](https://github.com/SilexMC/SilexLauncher/commit/235371399f550314578469e8bb70d6257fb3134f))
- **app**: 为筛选抽屉添加弹性展开动效（版本弹簧滑块与分类勾选弹跳） ([afecba9](https://github.com/SilexMC/SilexLauncher/commit/afecba9ddede98eec30b3c4ad35c7dcb84095eee))
- **content,app**: 保留 GIF/WebP 动图图标原始帧并在 UI 按魔数解码播放 ([c7b712f](https://github.com/SilexMC/SilexLauncher/commit/c7b712f774d2dc7970519476a987e8eed4304d7b))
- **content,app**: 为低亮度透明图标自动检测并补充浅色底衬 ([80072a0](https://github.com/SilexMC/SilexLauncher/commit/80072a0c4aa44a151e3c08923434c2cafe37e79e))
- **app**: 接入主页内存分配卡片真实探测数据并支持点击直达设置→启动 ([37fce9f](https://github.com/SilexMC/SilexLauncher/commit/37fce9fc9175ee3e05354d7baccaa34bdd87c905))
- **app**: 设置页存储板块新增远程资源缓存统计与一键清理 ([3f5ff85](https://github.com/SilexMC/SilexLauncher/commit/3f5ff852e033f8dc5348b27a5ea1d07f46cb93e5))
- **app**: 挂载全局共享缓存与图标管道，下载列表接入 SWR 与社区缓存图标 ([844ced4](https://github.com/SilexMC/SilexLauncher/commit/844ced4185f60eff0cdbfb7a3948a6c0ca622e5a))
- **content**: 新增独立 SWR 远程缓存库、128×128 WebP 图标管道与 Modrinth 镜像回退 ([67e4ebc](https://github.com/SilexMC/SilexLauncher/commit/67e4ebc1dc67596ede6a0bcb4ac9e813fe507458))
- **core**: 扩展社区资源 MCIM 镜像回退路由、缓存路径与连接池配置 ([9979d31](https://github.com/SilexMC/SilexLauncher/commit/9979d3129664d0840f8715c34d82afc8c74e24cf))
- **app**: 实例设置支持切换内置默认图标、修复悬停遮罩圆角并精简 Java 继承文案 ([c3e3cc9](https://github.com/SilexMC/SilexLauncher/commit/c3e3cc90be74d8a8c5943ed0c7c3828b95bb90b7))
- **core,app**: 升级自适应游戏内存分配策略并接入实例负载画像 ([818317e](https://github.com/SilexMC/SilexLauncher/commit/818317ea4e1960422c2bbcbd524546f4d36a04b9))
- **core,app**: 接入基于 sysinfo 的本机内存探测与自动分配策略 ([07a36b0](https://github.com/SilexMC/SilexLauncher/commit/07a36b03cd62ba51a0ef9c2e318c3321406cbce8))
- **app**: 安装 Fabric 实例时自动从 Modrinth 安装适配的 Fabric API ([2b35c8a](https://github.com/SilexMC/SilexLauncher/commit/2b35c8a99bb0dba7ef24465a89f6187a4cfe8f6a))
- **app**: 重构实例设置与导出页为等高零滚动双栏布局并统一管理按钮 ([7261dce](https://github.com/SilexMC/SilexLauncher/commit/7261dce270e6e9f10a02e68fd8be4977f523b17f))
- **app**: 重构实例网格与详情页，接入模组版本切换并移除按钮发光 ([8e178ec](https://github.com/SilexMC/SilexLauncher/commit/8e178ecf732e66ec2f0b2a34efb1f2f972beb3f1))
- **app**: 将设置页「性能」重构为「启动」并接入窗口、可见性与高级参数 ([ad31c9c](https://github.com/SilexMC/SilexLauncher/commit/ad31c9c2f799b80e05c60f1b2021d9cc291fabee))
- **core**: 新增全局启动配置模型并接入自定义信息与高级启动参数 ([696c961](https://github.com/SilexMC/SilexLauncher/commit/696c961a9c7ab466393310705b59847a56e43317))
- **app**: 重绘社区筛选卡与详情页版本分组，支持手输版本、多选分类与前置资源直出 ([97b0fed](https://github.com/SilexMC/SilexLauncher/commit/97b0fed1ca6037dc718ea3032a5749ec2c0f8b4e))
- **app**: 为 Windows 可执行文件嵌入 Silex Logo 多分辨率图标 ([f331872](https://github.com/SilexMC/SilexLauncher/commit/f3318723b98fa353cd8ee23e48b139bcc4ddbad5))
- **app**: 调优社区资源列表动效、每页条数切换及详情页交互 ([9f08e5f](https://github.com/SilexMC/SilexLauncher/commit/9f08e5f267d579285ef6ae9ad741c86af0bda59e))
- **core**: 支持持久化社区资源单页展示条数配置 ([e656ab4](https://github.com/SilexMC/SilexLauncher/commit/e656ab48100f9c05b1e0ed05f03cd6bff60cc9f0))
- **content**: 新增 MC 百科离线 slug 映射与编号直达解析 ([1e84a0a](https://github.com/SilexMC/SilexLauncher/commit/1e84a0a81ec2924b09ebec5d299ce5ace4c913e8))
- **app**: 实装实例设置与导出标签、外部导入及全局资源库统计 ([33c86b6](https://github.com/SilexMC/SilexLauncher/commit/33c86b668d17e6a90a11d9c0359495e3fba94818))
- **app**: 实装实例页内容与世界标签真实后端接入 ([4038ad1](https://github.com/SilexMC/SilexLauncher/commit/4038ad1f68e70dc938a8455748085af9b7b32d84))
- **app**: 实装下载页 Modrinth 5 类社区资源检索与详情安装 ([9b54211](https://github.com/SilexMC/SilexLauncher/commit/9b54211b081d14d4df260c84860160cd47b7f98b))
- **app**: 更新启动器徽标与加载器 SVG 图标并完善悬停高亮 ([829723d](https://github.com/SilexMC/SilexLauncher/commit/829723d3815540f97f9433d906d2a05c39687f9b))
- **app**: 迁移加载器图标至 assets SVG 并补齐稳定版分组与滚动条 ([6306cac](https://github.com/SilexMC/SilexLauncher/commit/6306cac0e4f333d01b88fd05daa4c54e6b4c7986))
- **app**: 接入下载页四大 Loader 版本选择与联合安装队列 ([30a8fe7](https://github.com/SilexMC/SilexLauncher/commit/30a8fe7ba135f01e3da57f5d2544b8e6e69c9bcf))
- **app**: 升级状态层至方案 A 独立实例并新增资源、社区与存档状态域 ([20d81a0](https://github.com/SilexMC/SilexLauncher/commit/20d81a0634f4e60c662acc7404e9baa64a08096f))
- **core**: 实现世界存档 NBT 解析与 1.20+ 快捷启动 ([dde1180](https://github.com/SilexMC/SilexLauncher/commit/dde11805ca2fdd608b703d55d27ee7d6ebc4cc29))
- **content**: 实现 .mrpack 整合包导入导出引擎并接入 cli modrinth ([3074182](https://github.com/SilexMC/SilexLauncher/commit/3074182a41e01cd2ab3e1128a857b101c7a2a480))
- **content**: 实现 Modrinth 资源安装、前置依赖解析与写时复制批量更新 ([d0b9198](https://github.com/SilexMC/SilexLauncher/commit/d0b9198e0d3400d9081100af3276ed3e59006a38))
- **content**: 实现 Modrinth v2 强类型 API 客户端与限流重试 ([9fcbf65](https://github.com/SilexMC/SilexLauncher/commit/9fcbf65626329be589cf5f7c243e65e24c613d6e))
- **core**: 实现 Forge/OptiFine 安装器、LoaderService 门面、cli loader 并完成防腐体检站 #2 ([8bcb2eb](https://github.com/SilexMC/SilexLauncher/commit/8bcb2ebfc405c3b731f1cdb582e0a6aed3aa6703))
- **core**: 实现受控 Processor 框架与 NeoForge 安装器 ([37ad005](https://github.com/SilexMC/SilexLauncher/commit/37ad0056069eb3d4063e3cdc857a35b0c8455665))
- **core**: 实现 Fabric 安装器并扩展镜像源 Loader 路由 ([2654982](https://github.com/SilexMC/SilexLauncher/commit/265498266984433ec96e823a7e5e7c623f141afd))
- **core**: 实现 version.json inheritsFrom 继承链合并引擎并打通启动参数拼装 ([199dc1e](https://github.com/SilexMC/SilexLauncher/commit/199dc1ec39a7de1301bebec4b279ef91427fd56e))
- **content**: 实现实例资源编排、自动纳管、硬链接秒复制、外部导入与 cli resource ([284c816](https://github.com/SilexMC/SilexLauncher/commit/284c816fa8b969b77eaccfc43c3d155eca154ed1))
- **content**: 实现嵌入式 SQLite 资源索引库、版本化迁移与引用计数查询 ([1a9c5d8](https://github.com/SilexMC/SilexLauncher/commit/1a9c5d82308a73c56f9bdf53cc6683a6e2faa798))
- **content**: 实现 6 类本地模组与资源包元数据解析器及容错回退 ([921eff5](https://github.com/SilexMC/SilexLauncher/commit/921eff5dfadb6aa5920ea52992c297d172c3655c))
- **content**: 实现 CAS 全局资源仓库、三哈希流式写入与硬链接原语 ([07616c6](https://github.com/SilexMC/SilexLauncher/commit/07616c66b1c770b593551352622cbb4ddf5dfd0d))
- **core**: 适配原版安装器与启动托管链路至方案 A 并自动回写游玩时长 ([9bf8d5a](https://github.com/SilexMC/SilexLauncher/commit/9bf8d5af285f73dfd73b78d99da8388224e3149b))
- **core**: 实现方案 A 独立实例清单模型、管理器与 cli instance 子命令 ([afa3c79](https://github.com/SilexMC/SilexLauncher/commit/afa3c796433138cb4e93915ee2f76496dd081c3d))
- **app**: 在主题设置中新增窗口级系统毛玻璃配置 ([f64e7e1](https://github.com/SilexMC/SilexLauncher/commit/f64e7e1f2edc541aaa67e32bb25606abcb01b58b))
- **app**: 升级 gpui-kit 1.1.0 并实装动效与交互细节修复 ([be8e298](https://github.com/SilexMC/SilexLauncher/commit/be8e2983335af354608afdf23c07688ab7202102))
- **app**: 实现独立实时脱敏日志窗口与虚拟滚动查看器 ([dfe5f64](https://github.com/SilexMC/SilexLauncher/commit/dfe5f6448565bef61e695acb2675315990efcfb5))
- **app**: 实现 7 项全局设置页、原子持久化与主题语言热切换 ([f8f9aa2](https://github.com/SilexMC/SilexLauncher/commit/f8f9aa2b6d3221586343b8f72c201c402a95b5a9))
- **app**: 实现原版下载中心、清单筛选与 60ms 节流并发任务队列 ([4686f35](https://github.com/SilexMC/SilexLauncher/commit/4686f35bac882540cf7f5cb08c9e4adef4b1d87c))
- **app**: 实现版本与实例管理页、四标签详情与单版本覆写配置 ([a4d365b](https://github.com/SilexMC/SilexLauncher/commit/a4d365b3a11961500bcba17b42db5d609b687148))
- **app**: 实现顶栏账号浮层小菜单、添加账号弹窗与双语错误引导 ([7c0f0ae](https://github.com/SilexMC/SilexLauncher/commit/7c0f0ae48782811f2e9f754c8af7b436cb6a784b))
- **app**: 实现主页双岛启动台、灵动状态岛与一键启动编排 ([f27c096](https://github.com/SilexMC/SilexLauncher/commit/f27c09648a571464ba280a90570460ade06669ee))
- **app**: 实现主壳层路由导航、全局浮层与双语字典体系 ([3e001ac](https://github.com/SilexMC/SilexLauncher/commit/3e001ac28876e4d80ebd1e58835b6f5678893875))
- **app**: 构建通用可复用 UI 积木库（components） ([911a4c9](https://github.com/SilexMC/SilexLauncher/commit/911a4c906d76b599420b6de83d4a61d5fc6b859f))
- **app**: 实现状态层、5000 行日志环缓冲与 60ms 节流桥接器 ([af77cf4](https://github.com/SilexMC/SilexLauncher/commit/af77cf488cb21f4ef016f4d700c294f0adaedec2))
- **app**: 建立燧石极简主题 Design Token 与 8 种强调色底座 ([24b4c89](https://github.com/SilexMC/SilexLauncher/commit/24b4c894c5a9d6bde1077d6f321e0cdabeb31e70))
- **launch**: 实现子进程托管、GBK 容错采流、实时脱敏与 silex-cli launch ([35daff4](https://github.com/SilexMC/SilexLauncher/commit/35daff437d93ae3ca6962a34225311cd1aeebb7f))
- **launch**: 实现 JVM 与游戏参数模板引擎及脱敏命令预览 ([8aef004](https://github.com/SilexMC/SilexLauncher/commit/8aef00404439348613b250c19797e25c9344feda))
- **minecraft**: 实现防 Zip Slip 的 Natives ZIP 安全解压器 ([5d81069](https://github.com/SilexMC/SilexLauncher/commit/5d81069495c4ce930290766caaf27dc23a9541e2))
- **instance**: 实现本地已安装版本扫描与 silex-instance.toml 单版本覆写配置 ([9e22494](https://github.com/SilexMC/SilexLauncher/commit/9e224945b5ec47b73d03e6fdbb4648d74e11ef3e))
- **java**: 实现跨平台 Java 探测器、主版本匹配契约与 silex-cli java ([ff8f2d0](https://github.com/SilexMC/SilexLauncher/commit/ff8f2d0e9028b1a6dd22f74411bb398b9ce367ac))
- **launch**: 实现 authlib-injector 自动下载、SHA-256 校验与 JVM 注入管理，收口阶段 C 状态 ([e2c809b](https://github.com/SilexMC/SilexLauncher/commit/e2c809bda41188f0b238d16ff5b53e8563deef8d))
- **auth**: 实现 Yggdrasil/ALI 外置登录编排、会话续期及 silex-cli auth yggdrasil ([6485c2e](https://github.com/SilexMC/SilexLauncher/commit/6485c2ecd011f6dedfc1508caf849615f087e3e5))
- **auth**: 实现离线与微软正版登录编排、静默续期及 silex-cli auth ([cae901d](https://github.com/SilexMC/SilexLauncher/commit/cae901d4c0e558fc1aba71c97f3119af6571f573))
- **auth**: 实现非敏感账号索引存储与统一 AccountService ([bb3f4f0](https://github.com/SilexMC/SilexLauncher/commit/bb3f4f049b43daf90d38e42158e135f5494c49ca))
- **auth**: 实现基于 OS Keyring 的分键分片 CredentialVault ([65f3d01](https://github.com/SilexMC/SilexLauncher/commit/65f3d01bbe4a62f5398add691bfcfbf9d79dc645))
- **minecraft**: 实现原版完整下载安装编排器与 silex-cli download 子命令 ([6a30be9](https://github.com/SilexMC/SilexLauncher/commit/6a30be9dea67923afe7eb0c9c12e242a4fe1f9a7))
- **minecraft**: 实现资源索引解析与去重 objects 下载任务生成 ([b394bf0](https://github.com/SilexMC/SilexLauncher/commit/b394bf0296a50e173c077bc6867541546fe9f1a7))
- **minecraft**: 实现依赖库 Maven 坐标解析与跨平台 natives 筛选 ([3202ea5](https://github.com/SilexMC/SilexLauncher/commit/3202ea5098bb9e84152173db69737d3bf7d8b95f))
- **minecraft**: 实现单版本元数据模型与 Mojang rules 规则引擎 ([535b7f1](https://github.com/SilexMC/SilexLauncher/commit/535b7f1182d3976838f180dcce3b74e74ae905f0))
- **minecraft**: 实现 version_manifest_v2 清单解析、筛选与镜像缓存拉取 ([e1429e7](https://github.com/SilexMC/SilexLauncher/commit/e1429e77128b4a9122ae018097ca67e38bce92b8))
- **net**: 实现多源并发 SHA1/SHA256 原子下载器与 wiremock 集成测试 ([a0e0d00](https://github.com/SilexMC/SilexLauncher/commit/a0e0d00c5b2e3c199186b3d31f3aef2dacab99e5))
- **net**: 实现共享 reqwest HTTP 客户端构建器与代理校验 ([0b9f1b5](https://github.com/SilexMC/SilexLauncher/commit/0b9f1b5f73265019f4824ba3740c5c1782e7e733))
- **config**: 实现 AppConfig 原子持久化与 TOML 损坏自愈 ([2f95fa0](https://github.com/SilexMC/SilexLauncher/commit/2f95fa07468e323ebf62f130452a7f25262c6ba3))
- **vscode**: 添加 VSCode 配置文件以优化开发环境 ([c04c104](https://github.com/SilexMC/SilexLauncher/commit/c04c1041b217bcf53f564f31f5e86152783d4d97))
- **workspace**: 搭建三层启动器骨架与工程化动态文档体系 ([cf5adee](https://github.com/SilexMC/SilexLauncher/commit/cf5adee525aa60f589b0042d1f605e84cbb30a8e))

### 问题修复

- **build**: 移除与 gpui 冲突的重复 Windows MANIFEST 资源嵌入 ([a6ed58b](https://github.com/SilexMC/SilexLauncher/commit/a6ed58b9f17842c63b58ba4e96118c708ffd4bf8))
- **editorconfig**: 移除对 json 和 jsonc 文件的缩进设置 ([eb1c457](https://github.com/SilexMC/SilexLauncher/commit/eb1c457bc27bd1c76ddf5d47f21d77453693e548))
- **app**: 修复设置文件中 packaging 文件夹的关联 ([51ad693](https://github.com/SilexMC/SilexLauncher/commit/51ad6931d1a880766ad2788acaf2ea8f80e1705f))
- **app**: Windows 下移除窗口最小化与最大化按钮的 on_click 阻断，恢复原生还原切换 ([bff1834](https://github.com/SilexMC/SilexLauncher/commit/bff1834e65e5e380d1a3590d83e65af435d0682d))
- **app**: 为标题栏窗口三键补全 WindowControlArea 修复最大化还原失效 ([05084ea](https://github.com/SilexMC/SilexLauncher/commit/05084ea0892fdcf67bd134ba39cc65d7f9ca9357))
- **ui**: 修复 Windows 从毛玻璃切换至云母材质时被残留 Acrylic 遮盖的问题 ([abecd7d](https://github.com/SilexMC/SilexLauncher/commit/abecd7d19066ba7b0a3772e482945d8d3d794958))
- **app**: 恢复顶栏导航胶囊为视觉居中以适配英文等宽标签布局 ([955d3cb](https://github.com/SilexMC/SilexLauncher/commit/955d3cbcfd21607fcba5b7c63923390c99a8d97a))
- **app**: 修复从实例内容浏览跳转社区模组页时图标批次被误取消导致图标不加载的问题 ([138fe09](https://github.com/SilexMC/SilexLauncher/commit/138fe0900b86cb1edb40ea1d4486d16c73d1eca7))
- **app**: 顶栏导航胶囊与衣柜底部皮肤名改为严格几何居中 ([6dca352](https://github.com/SilexMC/SilexLauncher/commit/6dca35284e21375709c31d11e7861c220052fa95))
- **test**: 使用 POSIX 八进制转义修复 Linux dash 下 GBK 日志解码单测 ([3f19bff](https://github.com/SilexMC/SilexLauncher/commit/3f19bff60e3056fdef4bb537794a649fc3a87b53))
- **app**: 运行时切换语言时实时同步输入框占位符与设置项下拉文案 ([7cb077d](https://github.com/SilexMC/SilexLauncher/commit/7cb077dd4471a1eed905a8108879ec0321ec31a9))
- **app**: 依据远端能力探测隐藏不支持上传的衣柜应用按钮并优化错误提示 ([0255889](https://github.com/SilexMC/SilexLauncher/commit/025588977b84dd39daeb2b72ad5893e4bc2ac27e))
- **core**: 按 Authlib-Injector 规范解析 uploadableTextures 并区分不支持上传的 404/405/501 错误 ([6577017](https://github.com/SilexMC/SilexLauncher/commit/6577017e01c28250b46de74c8627d3fd94c415aa))
- **skin**: 拆分独立舞台背景层渲染并新增透明边缘颜色扩张消除深色皮肤白边 ([987725d](https://github.com/SilexMC/SilexLauncher/commit/987725dbe848d477b9af4fa1564276d6da6f0ec4))
- **app**: 社区资源翻页或切换页数/分类时自动滚动回列表顶部 ([fb8fb97](https://github.com/SilexMC/SilexLauncher/commit/fb8fb97674a14ba72a98d38bf50001448f707405))
- **app**: 修复社区与实例图标 GPUI 资产回收并重构批量预取管线 ([06006bb](https://github.com/SilexMC/SilexLauncher/commit/06006bbc6f2cbc49264363c18eb8a4930aec7792))
- **core**: 支持年份版 Minecraft 的 NeoForge 版本前缀筛选 ([4e8aa38](https://github.com/SilexMC/SilexLauncher/commit/4e8aa38bf8b3ed46a006b38a8b728511ae6ab5f8))
- **app**: 为社区项目图标 img 绑定稳定 ID 以启用 GPUI 动图帧动画 ([323b798](https://github.com/SilexMC/SilexLauncher/commit/323b798c726176997efb06436f5d3ea652ab9c26))
- **app**: Modrinth _96.webp 缩略图优先尝试原始动图 WebP ([e90c89c](https://github.com/SilexMC/SilexLauncher/commit/e90c89c2a2944c9b61fd8db4b00734b767dc2528))
- **app**: 优化社区资源详情页版本分组排序，加载器不匹配时仍优先置顶目标 MC 版本 ([46ebc5e](https://github.com/SilexMC/SilexLauncher/commit/46ebc5e030ce11b94d4ff6df771a6ecfc53ae02c))
- **app**: 修复账号浮层点击外部/再点胶囊无法收起并调整头像胶囊留白 ([eba93e3](https://github.com/SilexMC/SilexLauncher/commit/eba93e30c2c1b01874cddfa3e2a8c7fb9a5af5f2))
- **cli**: 补齐 LaunchOptions 初始化缺失字段 ([c759f98](https://github.com/SilexMC/SilexLauncher/commit/c759f981d4906479536312ebdd047f1878a2a0cd))
- **app**: 为实例内容表格首尾行补齐圆角，修复悬停高亮顶出卡片外框 ([e2ee854](https://github.com/SilexMC/SilexLauncher/commit/e2ee854fc55a06f6257efb7d8b94f3a978f45648))
- **app**: 为像素方块与头像 SVG 补齐 256×256 固有尺寸，修复缩放发糊问题 ([72d3af5](https://github.com/SilexMC/SilexLauncher/commit/72d3af5c829bd96f30a2beb4984d24ae13751263))
- **app**: 固定日志行高并禁止换行，修复长日志重叠问题 ([54998c4](https://github.com/SilexMC/SilexLauncher/commit/54998c4b5eb79d46686691a2c7015cdad78b425b))
- **app**: 持久化游戏语言自动同步并在启动前写入 options.txt ([a748089](https://github.com/SilexMC/SilexLauncher/commit/a7480892c3ab8aae46ddf9d31cd12241753b7f36))
- **app**: 修复多卡片展开被吞问题，并接入目标实例版本推荐与同步 ([7bfe484](https://github.com/SilexMC/SilexLauncher/commit/7bfe4847c4ecc3aa7b9f05e3e5255f17396d1031))
- **app**: 打开目录前自动创建不存在路径，避免 Windows Explorer 回退到文档目录 ([51704c6](https://github.com/SilexMC/SilexLauncher/commit/51704c644168000c65e3db251be1d356c8c78160))
- **app**: 用 GPUI BackgroundExecutor 计时器替代节流通道中的 tokio::time，修复下载实例闪退 ([81a509d](https://github.com/SilexMC/SilexLauncher/commit/81a509de49a69ca1e0808f2643bfe6c45623ed90))
- **app**: 为应用主壳层挂载背景焦点句柄，点击空白区域自动失焦 ([9fb6613](https://github.com/SilexMC/SilexLauncher/commit/9fb66138148c16bc54e2caf899bda7b96b16f087))
- **app**: 修复社区分类切换异步竞态与 Toast 自动消失，接入单页条数持久化 ([e06b418](https://github.com/SilexMC/SilexLauncher/commit/e06b4189ad2e7e8307136a9c01f7e99032a75053))
- **app**: 移除徽标 SVG 白色底板与蒙版改用顶层闪电图形消除边缘露白 ([df872cd](https://github.com/SilexMC/SilexLauncher/commit/df872cd87b5fcad184aef293fc10c1966c269f8a))
- **core**: 完成第三轮防腐加固与全仓收口，并下线 ForceShared 选项 ([96bf082](https://github.com/SilexMC/SilexLauncher/commit/96bf08267e2b9bb9e17f9c9d3d14e2e84a71bba7))
- **core**: 完成第二轮防腐加固与缺陷修复 ([563c0bd](https://github.com/SilexMC/SilexLauncher/commit/563c0bd39f195981004fb9e85c5171eda040b587))
- **app**: 修复下载页卡片与列表行悬停高亮缺失圆角 ([df9ec39](https://github.com/SilexMC/SilexLauncher/commit/df9ec39cc69a52b596f923f3f0e64f80c7831567))
- **core**: 完成第一轮防腐加固与缺陷修复 ([16bfc3b](https://github.com/SilexMC/SilexLauncher/commit/16bfc3be620ee72c1694388db4ae802590667710))
- **content**: 完成防腐体检站 #1 阻断项修复并同步阶段 A–B 动态文档 ([6e97ace](https://github.com/SilexMC/SilexLauncher/commit/6e97ace36d9c394aca2e43d6d7e459328caa2d54))
- **app**: 最大化或全屏时右上角按钮切换为还原图标 ([5dfa55d](https://github.com/SilexMC/SilexLauncher/commit/5dfa55d82cd3f5245b00f1a6d17b12f28a77544e))
- **app**: 移除下载设置中的升级 Authlib 选项 ([c7462be](https://github.com/SilexMC/SilexLauncher/commit/c7462be6f5d6dff0d9656760276bd4b7c1a1bfc5))
- **app**: 对齐实例/Java/关于/下载页原型并将顶栏胶囊改为视觉居中 ([a85570b](https://github.com/SilexMC/SilexLauncher/commit/a85570b60e08d706531d34758206b323ac32b604))
- **app**: 移除日志窗空态多余的脱敏说明小字 ([eee1b8a](https://github.com/SilexMC/SilexLauncher/commit/eee1b8afa0cf345b32fb53d46ca56f0cab699ab3))
- **app**: 移除主按钮自发光并严格对齐通用/下载/语言/主题设置页原型 ([8caaac0](https://github.com/SilexMC/SilexLauncher/commit/8caaac04fe00bf406f07f172339affb1bf2c2f0f))
- **app**: 对齐首页空态、日志窗、下载安装页与性能页原型视觉 ([c79a066](https://github.com/SilexMC/SilexLauncher/commit/c79a066f89184fd22c0d2810b6631bc61742ce69))
- **app**: 改用 GPUI 原生 open_url 修复 Windows 微软登录链接被截断 ([5a28ed2](https://github.com/SilexMC/SilexLauncher/commit/5a28ed2b238cf6ef4450aae03b4f8e5016d6fc32))
- **app**: 修复 Windows 顶栏拖拽区域吞掉导航与按钮点击的问题 ([6e43139](https://github.com/SilexMC/SilexLauncher/commit/6e4313901249d0b00190e2c63698646cd84f2a70))
- **app**: 修复运行时图标资产缺失并逐页对齐冻结原型 UI ([0d0c962](https://github.com/SilexMC/SilexLauncher/commit/0d0c9623b3a5c9ad4b88fc878179e188c4f4f80d))

### 性能优化

- **app**: 接入 mimalloc 作为桌面端全局内存分配器 ([75793bf](https://github.com/SilexMC/SilexLauncher/commit/75793bfc3a5d707a263db0c8bf6a426ae43948ff))
- **build**: 优化 Release 体积、精简重复依赖并按需打包 Lucide 图标 ([ae1f713](https://github.com/SilexMC/SilexLauncher/commit/ae1f71312e486a87055ddc9cd70784e5658a3304))
- **app**: 将 SkinViewport 3D 软光栅移至后台线程异步执行并接入 4× MSAA 与入场摆动 ([9b3b2e9](https://github.com/SilexMC/SilexLauncher/commit/9b3b2e988b849ef80f34cacf02ff4cec493da9d8))
- **app**: 收敛 Tokio 运行时线程池规模与闲置保活时长 ([093b548](https://github.com/SilexMC/SilexLauncher/commit/093b5482fa4ae12c19aadeadc024eee8b0c142cd))
- **content**: 升级远程缓存至 v2、持久化底色判定并实施动图预算与自愈 ([f2b9130](https://github.com/SilexMC/SilexLauncher/commit/f2b9130666a126520a676b5e669329b83f5f756c))

### 重构优化

- **app**: 精简 Java 设置页标题并将托管下载卡片改为常驻折叠 ([e10a6bd](https://github.com/SilexMC/SilexLauncher/commit/e10a6bd3485ea3b97cef52728e0347704b5893ca))
- **app**: 拆分设置页与实例页超大文件并消除硬编码中文文案 ([d924e0c](https://github.com/SilexMC/SilexLauncher/commit/d924e0c36ae094520652f4ba6fdf3354dcfb3f4a))
- **app**: 拆分社区下载状态与视图模块并外置图标测试 ([91b6d6d](https://github.com/SilexMC/SilexLauncher/commit/91b6d6dfc1098ac6ed35e8cb04b6940b1e4643c8))
- **content**: 外置内联测试并拆分缓存与 Modrinth 客户端 ([3e4eae9](https://github.com/SilexMC/SilexLauncher/commit/3e4eae9ebf8c9e568f565937ebbff8ca1da9f1da))
- **core**: 外置 platform 模块内联测试满足物理分离红线 ([bd633f7](https://github.com/SilexMC/SilexLauncher/commit/bd633f7281f37254acd7957effe33c64dabc1e9e))
- **app**: 移除设置页下载分区三个未接线选项 ([8ce9456](https://github.com/SilexMC/SilexLauncher/commit/8ce9456f9478df6178e20d4a551b28ffeb02f27e))
- **app**: 将像素方块与头像迁为 SVG 资源并重构实例磁贴卡片尺寸 ([bd93e1c](https://github.com/SilexMC/SilexLauncher/commit/bd93e1c3235c3bd7ccd295a2493ac9df1abecb5d))
- **app**: 移除设置页「方案 A 全隔离」徽章与重复 blobs 卡片，目录卡片支持点击打开 ([cdf3c59](https://github.com/SilexMC/SilexLauncher/commit/cdf3c59dfc1471955ec01794559ada5c1607398c))
- **app**: 移除通用设置页切换 Minecraft 目录入口与相关动作 ([0d468ac](https://github.com/SilexMC/SilexLauncher/commit/0d468acee7ab05b24abfb673bf7e6d1d6d90658a))
- **app**: 移除左下角下载活动浮窗，统一由右下角灵动状态岛展示 ([269e617](https://github.com/SilexMC/SilexLauncher/commit/269e61792ec50813c90432e3e600aa048fad8b20))
- **app**: 优化实例空态、关于页 Wordmark 与通用设置目录卡片 ([99825f0](https://github.com/SilexMC/SilexLauncher/commit/99825f03b78d41b951072e54830178107b9077a0))
- **app**: 按 4 大业务域重排 state/runtime/pages 拓扑并消除供应商名泄漏 ([c145e0a](https://github.com/SilexMC/SilexLauncher/commit/c145e0aab693a224d20d90c39c60084bdfec6b82))
- **app**: 完成 Step 25 全量防腐审计并清零结构与超长函数阻断项 ([ac5600d](https://github.com/SilexMC/SilexLauncher/commit/ac5600da270b8062d800838af3ec03beb7a52289))
- **core**: 完成 v0.2 核心引擎与内容生态防腐体检站 #3 审计封板 ([ea0c827](https://github.com/SilexMC/SilexLauncher/commit/ea0c827e93a580685d43164490f02d68ba1bcd90))
- **core**: 落地 ADR-008 四域收拢、silex-content 建壳与方案 A 路径升级 ([422bbaf](https://github.com/SilexMC/SilexLauncher/commit/422bbaf7871093d41919fe932e4f3af58f37136e))
- **app**: 完成防腐体检站 #3 审计修复与架构文档同步 ([92b919c](https://github.com/SilexMC/SilexLauncher/commit/92b919c45fd2f4baf51f0a97691ca4db1d082f13))
- **app**: 将单元测试移出 src 目录至 tests/unit/mod.rs ([72e3023](https://github.com/SilexMC/SilexLauncher/commit/72e3023b838356a6bbefaedca9c872a9ea2695bb))
- 升级防腐门禁、实现生产与测试物理分离并归类拆分全部超长模块与测试目录 ([5309e06](https://github.com/SilexMC/SilexLauncher/commit/5309e0652e92831dbf298da1571c3bc48741aa37))
- **core**: 通过防腐体检站 #2，完成边界加固、消除顶层互依并同步阶段 D 文档 ([72b4659](https://github.com/SilexMC/SilexLauncher/commit/72b4659f43f9f1aa673b181e06beb926c2e2fdba))
- **core**: 通过防腐体检站 #1，消除模块循环依赖、拆分 installer 并加固路径安全校验 ([5f6e8d8](https://github.com/SilexMC/SilexLauncher/commit/5f6e8d8dab029b3da233533a1054d8660ad2a1b2))
- **core**: 树形化拆分核心引擎与 CLI 模块目录 ([bcfd765](https://github.com/SilexMC/SilexLauncher/commit/bcfd76550e6154c6b4d20a9bcd1452dd1861b3a1))

### 界面与代码风格

- **app**: 提取衣柜底栏左右胶囊布局以消除深层缩进格式差异 ([d7d6a57](https://github.com/SilexMC/SilexLauncher/commit/d7d6a57bc3fa337f4059ada7825c64b2235634cc))
- **app**: 将默认强调色调整为矿石天蓝（Sky） ([279a5f1](https://github.com/SilexMC/SilexLauncher/commit/279a5f1fd52837d8860a783863cfd6959561ec28))
- **app**: 精简衣柜变体按钮条件表达式以消除 rustfmt 跨版本行宽差异 ([0c4c86d](https://github.com/SilexMC/SilexLauncher/commit/0c4c86d21460b0d46a76228330aaa3a510fa29af))
- 按 rustfmt.toml 统一格式化工作区 Rust 代码 ([bb6245d](https://github.com/SilexMC/SilexLauncher/commit/bb6245d046f288ff3ed4f9393bee6463bcf413aa))
- **app**: 格式化 silex-app 源码 ([5fa08eb](https://github.com/SilexMC/SilexLauncher/commit/5fa08eb6df98f04cbfe4e6cf0cb240e74ffd468c))
- **app**: 放大详情页头部、社区列表与实例磁贴图标尺寸 ([1e155b7](https://github.com/SilexMC/SilexLauncher/commit/1e155b781d075a867a3c16bc0626d905caa714dc))
- **deps**: 将 Cargo.toml 长 features 列表格式化为多行 ([3d28b88](https://github.com/SilexMC/SilexLauncher/commit/3d28b88d89efb64eacc4e54f194a676ec697d359))
- **app**: 实例磁贴仅显示加载器类型并放大图标至 108×108 ([8671684](https://github.com/SilexMC/SilexLauncher/commit/86716840233c58061fd2ed9a7690b8a3b153db5b))
- **app**: 对齐 rustfmt 代码格式 ([ff50ae0](https://github.com/SilexMC/SilexLauncher/commit/ff50ae04fe96ee4a28626de9ddf3b5a5167d3691))
- **app**: 为社区与实例资源图标图片补齐圆角裁剪 ([e3858bb](https://github.com/SilexMC/SilexLauncher/commit/e3858bb12c415977a432fe0e6b2b286d04187fbb))
- **app**: 调整设置页左侧导航顺序（核心游戏功能优先） ([49d3e88](https://github.com/SilexMC/SilexLauncher/commit/49d3e88b3d51ead8d79e9b81ac82bb1070e5ef88))
- **app**: 为资源与社区图标容器添加纯白底色，避免透明 PNG 在暗色背景上显示不佳 ([280246f](https://github.com/SilexMC/SilexLauncher/commit/280246f7b91d7e43410867f034feb4dcd7873b9f))
- **app**: 放大关于页 Wordmark 并增加顶部留白（保持零滚动） ([bc47737](https://github.com/SilexMC/SilexLauncher/commit/bc47737d947bb239a3a48b41d7735c778c1a0ea2))
- **app**: 启动选项卡片改为默认折叠并移除自定义信息说明 ([d12e1ba](https://github.com/SilexMC/SilexLauncher/commit/d12e1ba79547d8ce202ca5f14d62d2c449b2b8fe))
- **app**: 调淡暗色主题下实心危险按钮红色 (#DC2626 -> #9E4747) ([0dada55](https://github.com/SilexMC/SilexLauncher/commit/0dada55e75aa614b1fd9c1f2c817cc4cb46f6784))
- **app**: 优化徽标尺寸与关于页居中布局并统一加载器分组与滚动条间距 ([261ff9b](https://github.com/SilexMC/SilexLauncher/commit/261ff9b1413cadeaea781a311e5e29b5940c2aaf))
- **core**: 统一格式化代码风格 ([ef8cfb2](https://github.com/SilexMC/SilexLauncher/commit/ef8cfb22d87f494cdd9e3ff687b068af03ab25b1))
- **app**: 参考 PCL CE 重构下载页加载器 UI 并接入弹性展开动效 ([f6353c3](https://github.com/SilexMC/SilexLauncher/commit/f6353c354a1717c685c65aca02576920cd93261b))
- **app**: 优化添加账号弹窗凹陷输入框并移除取消按钮 ([3738dc0](https://github.com/SilexMC/SilexLauncher/commit/3738dc05b6b074671ca14d2155fcc712acc0d288))
- **app**: 精简外置登录文案并补齐表单字段标签 ([7788c2f](https://github.com/SilexMC/SilexLauncher/commit/7788c2f799ce68789fd54c068f479d996fdd2140))
- **app**: 精简添加账号弹窗并加宽右上角账号胶囊 ([465eea5](https://github.com/SilexMC/SilexLauncher/commit/465eea5c3d90bee68381da061e0cba41627428f3))

### 文档更新

- 按职责分层重构 docs 目录架构并同步全局引用 ([ef160e8](https://github.com/SilexMC/SilexLauncher/commit/ef160e84cf43be211326e9e5bf70af1e75dbfb31))
- 更新行为准则、安全政策与双语贡献指南 ([24df547](https://github.com/SilexMC/SilexLauncher/commit/24df5470eed45ceeb28f76dd37b829eab745010d))
- 将 justfile 统一任务入口接入 AGENTS.md 并优化 pre-commit 检查范围 ([031bf40](https://github.com/SilexMC/SilexLauncher/commit/031bf405aa8c78c780bd6ab7f0abf99e5c8d3ff7))
- **changelog**: 使用 git-cliff 按提交历史生成 CHANGELOG.md ([83a5192](https://github.com/SilexMC/SilexLauncher/commit/83a5192f34b63751cc544925779a333ca0aaec05))
- **agents**: 补充原子化提交与善用 git-cliff 规范 ([e152a96](https://github.com/SilexMC/SilexLauncher/commit/e152a9684c32a76f5122ffc678527c26877a29b6))
- 优化面向玩家的 README 文案并放大 Wordmark 比例 ([b1ac3db](https://github.com/SilexMC/SilexLauncher/commit/b1ac3db8e29c85d0e8dd64bef4a73318abb66ba9))
- 参照极简风格重写 README 并新增亮暗双模 Wordmark ([aef0c5a](https://github.com/SilexMC/SilexLauncher/commit/aef0c5a03ba45548777efd053bec8387483c1fae))
- **ui**: 冻结前端交互原型并补充 GPUI 复刻打磨交接备忘 ([c8d0f38](https://github.com/SilexMC/SilexLauncher/commit/c8d0f38007aff5bcbac5bad58ef3d5c8ff336d50))
- **ui**: 收窄账号浮层菜单并精简主视图操作项 ([5ec1f88](https://github.com/SilexMC/SilexLauncher/commit/5ec1f88578e58e613cf9bdf9c495c8d644e5febd))
- **ui**: 移除独立账号页并改为顶栏头像浮层菜单与原地切号视图 ([a9ad1f2](https://github.com/SilexMC/SilexLauncher/commit/a9ad1f204ececaa5df5360acd605863a3c3f6e1e))
- **ui**: 扩充设置下载页游戏资源与社区资源获取行为配置项 ([4235f66](https://github.com/SilexMC/SilexLauncher/commit/4235f66db236228d4adcfaa54b26a29bc221234a))
- **ui**: 优化实例导出页双栏布局并移除设置页建议与反馈项 ([cc6ea3e](https://github.com/SilexMC/SilexLauncher/commit/cc6ea3e61d6598f213168a76014eaed4dcd1838f))
- **ui**: 更新全局设置页（性能/Java/关于）与实例设置/导出规范 ([231921b](https://github.com/SilexMC/SilexLauncher/commit/231921b2e6b49668b7621b9cffca504b0154a94a))
- **ui**: 更新实例详情页为内容、世界与精简设置三标签 ([5d94c15](https://github.com/SilexMC/SilexLauncher/commit/5d94c15b53dfb6954679827ddc4b4e481da73fd6))
- **ui**: 更新实例页为正方形磁贴网格与极简搜索排序规范 ([4f4a9e6](https://github.com/SilexMC/SilexLauncher/commit/4f4a9e6fdb99668a43018991a8420a7bc1c67e0c))
- **ui**: 补充下载页 MC 安装配置页与社区资源检索详情页规范 ([028ba35](https://github.com/SilexMC/SilexLauncher/commit/028ba35d4d73ae3b65fb3801c6bc6e3e65da929e))
- **ui**: 下载页采用 PCL 风格极简左栏与折叠版本分类规范 ([e3211c6](https://github.com/SilexMC/SilexLauncher/commit/e3211c6356f343ee7da22b45d9604e658aad94ab))
- **ui**: 顶栏导航标签修正为主页/实例/下载/设置 ([487330f](https://github.com/SilexMC/SilexLauncher/commit/487330f0005b5930d80b10e262b48d8efe92338d))
- **ui**: 禁止顶栏导航胶囊弹角标并引入右下角灵动状态岛规范 ([7055964](https://github.com/SilexMC/SilexLauncher/commit/7055964c4abfcfda8d413e80fdd27bb15af2e194))
- **ui**: 顶栏导航胶囊改为左右控件间视觉等距居中 ([4934486](https://github.com/SilexMC/SilexLauncher/commit/49344868e5ea106111263b9f2f408207966585d7))
- **ui**: 顶栏导航精简为二字标签并严格绝对居中 ([b3a06d3](https://github.com/SilexMC/SilexLauncher/commit/b3a06d3f5ec0e1317ef132e765778ead22c2c615))
- **ui**: 首页右下角保留实时内存状态小岛台规范 ([a2224f1](https://github.com/SilexMC/SilexLauncher/commit/a2224f16c56b850f8b4f5296023d2d9c9188087a))
- **ui**: 精简顶栏重复账号入口与首页纯净启动岛台规范 ([1672a0b](https://github.com/SilexMC/SilexLauncher/commit/1672a0b36c7064fe00fdfc331f2b7d40e707006f))
- **ui**: 冻结 Step 22.5 视觉基线原型并记录玩家向精简文案原则 ([70e53ee](https://github.com/SilexMC/SilexLauncher/commit/70e53eeea24ed2219f7bf62a356d4984a5c38db8))
- **ui**: 升级为 Silex 原创燧石极简设计规范与顶栏双栏布局 ([1dfc0d5](https://github.com/SilexMC/SilexLauncher/commit/1dfc0d55b10ab351059e27dd50b07b7cddd52ab9))
- 更新版权信息，添加 Oppenheymu 和 SilexMC/SilexLauncher 贡献者 ([745c543](https://github.com/SilexMC/SilexLauncher/commit/745c543a6630bec2b77d8deb6edd3eeff2b1e31c))
- **ui**: 补充前端视觉基线原型与 GPUI 1:1 复刻约束 ([2b0599d](https://github.com/SilexMC/SilexLauncher/commit/2b0599d7bf7730101b91671681687379901250b9))
- **ui**: 定型 v0.1 现代双轨 UI 设计规范与 gpui-kit 技术探针基线 ([84d2384](https://github.com/SilexMC/SilexLauncher/commit/84d23843c0eaad1b1f44c03feaa919a4adee4099))

### 测试相关

- **app**: 修复过期单元测试与断言并消除 panic 违规 ([5bed653](https://github.com/SilexMC/SilexLauncher/commit/5bed6538f152d360549e99a83b6c0443d0a58abb))
- **core**: 补齐 LaunchOptions 集成测试新增字段 ([8deb94d](https://github.com/SilexMC/SilexLauncher/commit/8deb94d240bad1ee8286b73068b35f9e2cfa29ed))

### 依赖更新

- **deps**: 同步 Cargo.lock 中工作区包版本号至 1.0.0 ([8fd8d87](https://github.com/SilexMC/SilexLauncher/commit/8fd8d875d7e59778164be4209cf10e5a1b0f000b))
- **deps**: 将 deny.toml 多版本依赖检查调整为 allow 以减少上游噪声 ([c66d690](https://github.com/SilexMC/SilexLauncher/commit/c66d6909a780b90acfca38f4effb0eb6594e3fe2))
- **deps**: 升级 sysinfo、sha1、sha2、rusqlite 与 zip 并修复安全通告 ([3e5ce9d](https://github.com/SilexMC/SilexLauncher/commit/3e5ce9da9091f9a2a643a0bb84619f43da1b4b6d))
- **deps**: 将 mc-authkit 切换为 crates.io 2.0.0 依赖 ([a1d2b8d](https://github.com/SilexMC/SilexLauncher/commit/a1d2b8d9c167cc8a6311112eb4c7d652a965518f))
- **deps**: Bump the github-actions group with 3 updates ([#1](https://github.com/SilexMC/SilexLauncher/issues/1)) ([d539ad4](https://github.com/SilexMC/SilexLauncher/commit/d539ad4c94473cd0dd6223b52b29b38ac8ab93ae))

### 构建与 CI

- **release**: 完善跨平台打包模板、build.rs 原生资源与三端发布工作流 ([abc6255](https://github.com/SilexMC/SilexLauncher/commit/abc6255aa14f4b1a102b883fc9d553cc930e2a9e))
- 重构三层按需 CI 门禁并启用自动分诊工作流 ([c4df97f](https://github.com/SilexMC/SilexLauncher/commit/c4df97fc720c00f094423fb71b98de977cdb2c43))

### 杂项维护

- **package**: 更新版本号至 1.0.0 ([6a3d130](https://github.com/SilexMC/SilexLauncher/commit/6a3d130867235e0ae5f6a815603e73fd96c965a7))
- **i18n**: 移除未使用的 settings.java_download_btn 键 ([418d7a1](https://github.com/SilexMC/SilexLauncher/commit/418d7a117b577a841626b105d28387af51aa40a3))
- **i18n**: 清理未使用的孤儿翻译键 ([ad44f60](https://github.com/SilexMC/SilexLauncher/commit/ad44f6077a034bb44715bbba0e39c8a62cdf80a0))
- **i18n**: 清理未使用的孤儿翻译键 ([5b663d6](https://github.com/SilexMC/SilexLauncher/commit/5b663d60ddb38426284c0e2a03da3c0a14eb65b0))
- **ci**: 完善工程化配置、Git Hooks、CodeQL 与依赖治理 ([424276b](https://github.com/SilexMC/SilexLauncher/commit/424276b8a0b3860d4f2b06380bc641d7be4428b5))
- **config**: 接入 tombi/clippy 配置、优化 release 构建与工具链 ([f4a7b07](https://github.com/SilexMC/SilexLauncher/commit/f4a7b076ceac35f4c6cf6b7534d1facc0169821d))
- **vscode**: 更新 Rust 分析器配置以增强代码检查和格式化 ([dc22e31](https://github.com/SilexMC/SilexLauncher/commit/dc22e31a19e5fff58598731d58d52ceb21ec00ba))
- **git**: 更新 .gitignore 以正确忽略 .vscode 目录 ([c9312cb](https://github.com/SilexMC/SilexLauncher/commit/c9312cb33af3963ff23b30638f6169c9668ad00d))
- **vscode**: 在文件嵌套规则中补充 cliff、deny 与 rustfmt 配置 ([3d1bb6e](https://github.com/SilexMC/SilexLauncher/commit/3d1bb6ea3b7e3283155bbf5f82779834c3999ab8))
- **git**: 完善 .gitattributes 换行与二进制规则并收敛 .gitignore ([e3a0912](https://github.com/SilexMC/SilexLauncher/commit/e3a09126dc29e656996a56b91527d1f894f5dfea))
- 新增 Cargo、rustfmt、deny 与 git-cliff 配置并同步 AGENTS.md ([6ca7e4b](https://github.com/SilexMC/SilexLauncher/commit/6ca7e4b2eef839df6e4fb95b5c0d430befce1c45))
- **i18n**: 清理 60 个死键并修复缺失键 instances.empty_title ([eba8414](https://github.com/SilexMC/SilexLauncher/commit/eba8414a2f9b3d01d4ef74505e5bd9187c2803bb))
- **app**: 清理未使用的 dead_code 函数，消除编译警告 ([d0160b6](https://github.com/SilexMC/SilexLauncher/commit/d0160b65678c6860cefb53bc89cff20f75f6c93a))
- **app**: 清理双语字典中 81 个未使用的孤儿键 ([32dc50c](https://github.com/SilexMC/SilexLauncher/commit/32dc50c2d61cab25dc00d9dd2d8fe6b5ae4d28a1))
- **github**: 对齐 Napuketto 规范补齐协作文档、多模板与自动化配置 ([20e9e58](https://github.com/SilexMC/SilexLauncher/commit/20e9e5894fcd70863fc058d84c2815973ef54780))
- **github**: 补充发布工作流、安全政策与协作模板 ([7fff5c6](https://github.com/SilexMC/SilexLauncher/commit/7fff5c6a4493cc49dbcabe2888f1aece51f1b9fa))
<!-- generated by git-cliff -->
