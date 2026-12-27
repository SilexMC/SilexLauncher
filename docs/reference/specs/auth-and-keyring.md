# 账号认证与凭据安全规范

## 认证协议边界

`silex-core` 通过 `mc-authkit`（crates.io `2.0.0`）完成全部协议交互，不在启动器内重复实现 OAuth2 / XBL / XSTS / Yggdrasil / 离线 UUIDv3 协议：

- **微软正版**：支持 Device Code Flow、Authorization Code + PKCE（启用 `loopback-server`）与静默 `refresh_token` 续期；保留 `XstsErrorCode` 强类型映射，由 UI 层转换为中文指引。
- **Yggdrasil / authlib-injector**：自动执行 ALI 元数据探测、两步式多角色选择，并持久化 `prefetched` Base64 原文供启动注入。
- **离线登录**：按 Mojang `OfflinePlayer:<username>` 规范生成 UUIDv3。

## Azure App `client_id` 注入规则

1. 桌面启动器属于 OAuth 2.0 Public Client，仅使用公开 `client_id`，**严禁存在任何 `client_secret`**。
2. `silex-core` 不硬编码 `client_id`，由调用方通过配置结构显式传入。
3. `silex-app` 与 `silex-cli` 的读取优先级：
   - `silex-cli`：`--client-id` 命令行参数 > 运行时环境变量 `SILEX_MS_CLIENT_ID` > 编译期环境变量 `option_env!("SILEX_MS_CLIENT_ID")` / 默认官方公开 ID（`c7ed5fd1-6fc9-4702-a507-748d25bb1e8b`）；
   - `silex-app`：运行时环境变量 `SILEX_MS_CLIENT_ID` > 编译期环境变量 `option_env!("SILEX_MS_CLIENT_ID")` > 默认官方公开 ID（`c7ed5fd1-6fc9-4702-a507-748d25bb1e8b`）。

## 凭据分层与 OS Keyring 约束

| 数据类别 | 存储位置 | 安全要求 |
| --- | --- | --- |
| 账号索引（ID、类型、用户名、UUID、皮肤 URL、Yggdrasil API 根、选中态、`token_expires_at`、`offline_skin_id`、`offline_skin_variant`） | 本地配置目录 `accounts.toml` | 允许明文存储，禁止包含任何令牌字段（读写双端执行 `FORBIDDEN_SECRET_KEYS` 黑名单校验：`access_token`、`refresh_token`、`client_token`、`password`、`secret`；命中时走 `SensitiveViolation` 净化隔离恢复而非备份明文） |
| 敏感令牌（`access_token`、`refresh_token`、`client_token`） | 仅写入 OS Keyring（`CredentialVault`） | Windows 凭据管理器 / macOS Keychain / Linux Secret Service；服务名固定 `org.silexmc.SilexLauncher` |

- **抽象隔离**：`silex-core` 通过 `CredentialVault` trait 隔离存储实现；单测使用 `InMemoryVault`，生产默认使用 `OsKeyringVault`（基于 `keyring = "4.2"` 原生后端）；`AccountService` 支持 `VaultMode::Persistent` 与 `VaultMode::InMemorySession`。
- **Windows 2560 字节上限 v2 分代分片**：针对 Windows 凭据管理器单条 `CredentialBlob` 的 2560 字节硬上限，`OsKeyringVault` 将 `access_token`、`refresh_token`、`client_token` 独立分键，并按 1024 字节定长采用 **v2 分代两阶段提交与字段级回滚**（元值 `v2:<gen>:<count>`，分片键 `{record_id}:{field}:gen:{generation}:chunk:{index}`，单字段上限 `MAX_CHUNKS_PER_FIELD = 256`，拼装缓冲使用 `zeroize::Zeroizing`）；保留旧版 `v1:<count>` 与 `{record_id}:{field}:{index}` 的读取与清理兼容。
- **不可用降级红线**：**绝不允许回退到明文磁盘文件**。若系统 Keyring 不可用，返回 `CoreError::KeyringUnavailable`，UI 明确提示用户检查系统凭据服务，并仅允许本次内存会话登录（退出即销毁）。
- **脱敏与衣柜入口**：所有令牌载体沿用 `mc-authkit::SecretToken`（`Debug` 恒输出 `[REDACTED]`，释放时 `ZeroizeOnDrop`）；顶栏账号浮层（`pages/accounts/popover.rs`）提供直达衣柜（`NavRoute::Wardrobe`）的快捷入口，用于管理离线账号绑定的本地皮肤。
