//! 核心错误到面向玩家多语言文案的本地化映射。

use rust_i18n::t;
use silex_core::{CoreError, VaultErrorKind};

/// 将 `silex-core` 强类型错误映射为面向玩家的本地化友好文案。
pub(crate) fn localize_core_error(err: &CoreError) -> String {
    match err {
        CoreError::KeyringUnavailable { .. } => t!("errors.keyring_unavailable").to_string(),
        CoreError::Vault {
            kind: VaultErrorKind::Corrupted,
            ..
        } => t!("errors.vault_corrupted").to_string(),
        CoreError::NoCompatibleJava { required } => {
            format!("{} (Java {required})", t!("errors.java_mismatch"))
        }
        CoreError::JavaVersionMismatch { required, found } => {
            format!("{} (Java {required} / {found})", t!("errors.java_mismatch"))
        }
        CoreError::InvalidJavaPath { path } => {
            format!("{}: {}", t!("errors.invalid_custom_java"), path.display())
        }
        CoreError::Mirror { .. } | CoreError::DownloadFailed { .. } => {
            t!("errors.network_failed").to_string()
        }
        _ => format!("{}: {}", t!("home.launch_failed"), err),
    }
}
