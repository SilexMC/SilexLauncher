//! 统一账号编排服务（`AccountService`）门面。

mod coordinator;
mod microsoft;
mod persistence;
mod yggdrasil;

pub use coordinator::{AccountService, VaultMode};
pub use microsoft::{DEFAULT_TOKEN_REFRESH_LEEWAY, MicrosoftPkceLoopbackOptions};
pub use yggdrasil::{PendingYggdrasilSelection, YggdrasilLoginOutcome};
