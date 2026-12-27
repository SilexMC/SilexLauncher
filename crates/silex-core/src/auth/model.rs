//! 账号元数据索引与敏感令牌载荷模型。

use mc_authkit::SecretToken;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::skin::SkinModelVariant;

/// OS Keyring 中注册的统一服务标识名。
pub const KEYRING_SERVICE_NAME: &str = "org.silexmc.SilexLauncher";

/// 账号类型分类。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AccountKind {
    /// 微软正版账号。
    Microsoft,
    /// Yggdrasil / authlib-injector 第三方认证账号。
    Yggdrasil {
        /// 规范化后的 ALI API 根地址。
        api_root: String,
        /// 用于 `-Dauthlibinjector.yggdrasil.prefetched` 的原文 Base64 编码元数据。
        prefetched_base64: Option<String>,
    },
    /// 离线账号（UUIDv3）。
    Offline,
}

/// 可持久化到本地配置文件的非敏感账号摘要（严禁包含任何令牌字段）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSummary {
    /// 启动器内部账号记录 ID，同时用作 OS Keyring 的凭据键。
    pub record_id: Uuid,
    /// 游戏角色名称。
    pub username: String,
    /// 游戏角色 UUID。
    pub profile_uuid: Uuid,
    /// 账号认证类型及公开元信息。
    pub kind: AccountKind,
    /// 可选皮肤纹理公开地址（非敏感）。
    #[serde(default)]
    pub skin_url: Option<String>,
    /// 访问令牌的预计过期 Unix 秒级时间戳（仅用于启动前静默续期判定，非敏感）。
    #[serde(default)]
    pub token_expires_at: Option<i64>,
    /// 离线账号绑定的本地衣柜皮肤 ID（仅离线账号使用，非敏感）。
    #[serde(default)]
    pub offline_skin_id: Option<Uuid>,
    /// 离线账号绑定的皮肤手臂模型变体（Classic / Slim，仅离线账号使用，非敏感）。
    #[serde(default)]
    pub offline_skin_variant: Option<SkinModelVariant>,
}

/// 存入 OS Keyring 的敏感令牌载荷。
///
/// 所有字段统一包装在 [`SecretToken`] 中：`Debug` 输出恒为 `[REDACTED]`，释放时自动清零内存。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StoredSecrets {
    /// 游戏会话访问令牌（离线账号可为空）。
    pub access_token: Option<SecretToken>,
    /// 微软 OAuth2 刷新令牌（用于静默续期）。
    pub refresh_token: Option<SecretToken>,
    /// Yggdrasil 客户端标识令牌。
    pub client_token: Option<SecretToken>,
}

impl StoredSecrets {
    /// 当所有敏感令牌字段均为空时返回 `true`。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.access_token.is_none() && self.refresh_token.is_none() && self.client_token.is_none()
    }
}
