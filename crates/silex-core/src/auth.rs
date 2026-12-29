//! Layer 2 账号编排模型与 OS Keyring 凭据存储抽象域。
//!
//! 认证协议全部委托给 [`mc_authkit`]；本模块负责将“非敏感账号索引”与“敏感令牌凭据”严格分层，
//! 并通过 [`CredentialVault`] 约束仅使用操作系统原生凭据库（OS Keyring）。

pub use mc_authkit;

mod keyring;
pub(crate) mod model;
mod service;
mod store;
mod vault;

pub use model::{AccountKind, AccountSummary, StoredSecrets};
pub use service::{
    AccountService, DEFAULT_TOKEN_REFRESH_LEEWAY, MicrosoftPkceLoopbackOptions,
    PendingYggdrasilSelection, VaultMode, YggdrasilLoginOutcome,
};
pub use store::{AccountLoadOutcome, AccountLoadStatus, AccountStore, AccountsIndex};
pub use vault::{CredentialVault, InMemoryVault};
