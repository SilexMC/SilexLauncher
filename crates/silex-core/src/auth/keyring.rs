//! 操作系统原生凭据库（OS Keyring）后端门面。

mod backend;
mod meta;
mod vault;

pub(crate) use vault::OsKeyringVault;
