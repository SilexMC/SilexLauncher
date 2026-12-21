//! 非敏感账号索引（`accounts.toml`）的原子持久化与防令牌泄露校验。
//!
//! 本模块仅持久化账号公开元数据（ID、用户名、UUID、类型、皮肤 URL、令牌过期时间戳与选中态），
//! 在序列化与反序列化两端均强制校验，严禁任何敏感令牌字段落盘。

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::model::AccountSummary;
use crate::config::LauncherPaths;
use crate::error::{CoreError, Result};

/// 禁止出现在 `accounts.toml` 中的敏感字段名黑名单。
const FORBIDDEN_SECRET_KEYS: [&str; 5] = [
    "access_token",
    "refresh_token",
    "client_token",
    "password",
    "secret",
];

/// 可持久化到 `accounts.toml` 的非敏感账号索引表。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountsIndex {
    /// 当前选中的活跃账号 `record_id`。
    #[serde(default)]
    pub active_account_id: Option<Uuid>,
    /// 已登记的非敏感账号列表。
    #[serde(default)]
    pub accounts: Vec<AccountSummary>,
}

impl AccountsIndex {
    /// 从 TOML 文本解析账号索引，并拒绝包含敏感令牌字段的文件。
    pub fn from_toml_str(raw: &str) -> Result<Self> {
        let value: toml::Value = toml::from_str(raw).map_err(|err| CoreError::InvalidConfig {
            detail: format!("failed to parse accounts.toml: {err}"),
        })?;
        ensure_no_forbidden_keys(&value)?;

        let mut index: Self = value.try_into().map_err(|err| CoreError::InvalidConfig {
            detail: format!("failed to decode accounts index: {err}"),
        })?;
        index.normalize_active_account();
        Ok(index)
    }

    /// 将账号索引序列化为格式化 TOML，并在落盘前再次校验不含敏感字段。
    pub fn to_toml_string(&self) -> Result<String> {
        let mut normalized = self.clone();
        normalized.normalize_active_account();
        let rendered =
            toml::to_string_pretty(&normalized).map_err(|err| CoreError::InvalidConfig {
                detail: format!("failed to serialize accounts index: {err}"),
            })?;
        let value: toml::Value =
            toml::from_str(&rendered).map_err(|err| CoreError::InvalidConfig {
                detail: format!("failed to verify serialized accounts index: {err}"),
            })?;
        ensure_no_forbidden_keys(&value)?;
        Ok(rendered)
    }

    /// 查找指定 `record_id` 对应的账号摘要。
    #[must_use]
    pub fn find(&self, record_id: Uuid) -> Option<&AccountSummary> {
        self.accounts
            .iter()
            .find(|item| item.record_id == record_id)
    }

    /// 返回当前活跃账号摘要（若存在）。
    #[must_use]
    pub fn active_account(&self) -> Option<&AccountSummary> {
        let active_id = self.active_account_id?;
        self.find(active_id)
    }

    /// 确保 `active_account_id` 始终指向列表中的有效账号，否则自动修正。
    pub(crate) fn normalize_active_account(&mut self) {
        if let Some(active_id) = self.active_account_id
            && self.accounts.iter().any(|item| item.record_id == active_id)
        {
            return;
        }
        self.active_account_id = self.accounts.first().map(|item| item.record_id);
    }
}

/// `accounts.toml` 加载结果状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountLoadStatus {
    /// 从现有索引文件正常加载。
    Loaded,
    /// 索引文件不存在，返回空索引（不自动写盘）。
    CreatedDefault,
    /// 索引文件损坏，已备份至 `.corrupted.bak` 并回退为空索引。
    RecoveredFromCorruption {
        /// 损坏文件的备份路径。
        backup_path: PathBuf,
        /// 触发恢复的诊断原因。
        reason: String,
    },
}

/// `accounts.toml` 加载结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountLoadOutcome {
    /// 生效的非敏感账号索引。
    pub index: AccountsIndex,
    /// 加载状态说明。
    pub status: AccountLoadStatus,
}

/// `accounts.toml` 原子持久化存储管理器。
#[derive(Debug, Clone)]
pub struct AccountStore {
    accounts_path: PathBuf,
}

impl AccountStore {
    /// 基于标准应用目录构造账号索引存储管理器。
    #[must_use]
    pub fn from_paths(paths: &LauncherPaths) -> Self {
        Self::new(paths.accounts_file())
    }

    /// 使用指定的索引文件路径构造账号索引存储管理器。
    #[must_use]
    pub fn new(accounts_path: PathBuf) -> Self {
        Self { accounts_path }
    }

    /// 返回当前管理的账号索引文件路径。
    #[must_use]
    pub fn accounts_path(&self) -> &Path {
        &self.accounts_path
    }

    /// 加载非敏感账号索引；文件缺失时返回空索引，内容损坏时备份至 `.corrupted.bak` 并回退。
    pub fn load(&self) -> Result<AccountLoadOutcome> {
        let raw = match fs::read_to_string(&self.accounts_path) {
            Ok(content) => content,
            Err(err) if err.kind() == ErrorKind::NotFound => {
                return Ok(AccountLoadOutcome {
                    index: AccountsIndex::default(),
                    status: AccountLoadStatus::CreatedDefault,
                });
            }
            Err(err) if err.kind() == ErrorKind::InvalidData => {
                return self.recover_from_corruption(err.to_string());
            }
            Err(source) => return Err(io_err(&self.accounts_path, source)),
        };

        match AccountsIndex::from_toml_str(&raw) {
            Ok(index) => Ok(AccountLoadOutcome {
                index,
                status: AccountLoadStatus::Loaded,
            }),
            Err(err) => self.recover_from_corruption(err.to_string()),
        }
    }

    /// 以“临时文件写入 + `sync_all` + 原子重命名”的方式持久化账号索引。
    pub fn save(&self, index: &AccountsIndex) -> Result<()> {
        let content = index.to_toml_string()?;

        if let Some(parent) = self.accounts_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|source| io_err(parent, source))?;
        }

        let tmp_path = temp_file_path(&self.accounts_path);
        let write_result = (|| -> std::io::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp_path)?;
            file.write_all(content.as_bytes())?;
            file.sync_all()?;
            Ok(())
        })();

        if let Err(source) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(io_err(&tmp_path, source));
        }

        if let Err(source) = fs::rename(&tmp_path, &self.accounts_path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(io_err(&self.accounts_path, source));
        }

        Ok(())
    }

    /// 将损坏或违规的索引文件备份为 `<原文件名>.corrupted.bak` 并回退为空索引。
    fn recover_from_corruption(&self, reason: String) -> Result<AccountLoadOutcome> {
        let backup_path = corrupted_backup_path(&self.accounts_path);
        if let Err(source) = fs::remove_file(&backup_path)
            && source.kind() != ErrorKind::NotFound
        {
            return Err(io_err(&backup_path, source));
        }

        fs::rename(&self.accounts_path, &backup_path)
            .map_err(|source| io_err(&self.accounts_path, source))?;

        Ok(AccountLoadOutcome {
            index: AccountsIndex::default(),
            status: AccountLoadStatus::RecoveredFromCorruption {
                backup_path,
                reason,
            },
        })
    }
}

/// 递归扫描 TOML 树，确保不存在任何禁止落盘的敏感令牌键名。
fn ensure_no_forbidden_keys(value: &toml::Value) -> Result<()> {
    match value {
        toml::Value::Table(table) => {
            for (key, child) in table {
                let lowered = key.to_ascii_lowercase();
                if FORBIDDEN_SECRET_KEYS.contains(&lowered.as_str()) {
                    return Err(CoreError::InvalidConfig {
                        detail: format!(
                            "forbidden sensitive field '{key}' is not allowed in accounts.toml"
                        ),
                    });
                }
                ensure_no_forbidden_keys(child)?;
            }
        }
        toml::Value::Array(items) => {
            for item in items {
                ensure_no_forbidden_keys(item)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn temp_file_path(path: &Path) -> PathBuf {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("accounts.toml");
    let tmp_name = format!(".{file_name}.{}.tmp", Uuid::new_v4());
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(tmp_name),
        _ => PathBuf::from(tmp_name),
    }
}

fn corrupted_backup_path(path: &Path) -> PathBuf {
    let mut backup = path.as_os_str().to_os_string();
    backup.push(".corrupted.bak");
    PathBuf::from(backup)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::AccountKind;

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(prefix: &str) -> Result<Self> {
            let dir = std::env::temp_dir().join(format!("silex-{prefix}-{}", Uuid::new_v4()));
            fs::create_dir_all(&dir).map_err(|source| io_err(&dir, source))?;
            Ok(Self(dir))
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn accounts_store_roundtrip_and_rejects_forbidden_secret_fields() -> Result<()> {
        let guard = TempDirGuard::new("accounts-store")?;
        let paths = LauncherPaths::from_root(guard.path());
        let store = AccountStore::from_paths(&paths);

        let initial = store.load()?;
        assert_eq!(initial.status, AccountLoadStatus::CreatedDefault);
        assert!(initial.index.accounts.is_empty());

        let record_id = Uuid::new_v4();
        let index = AccountsIndex {
            active_account_id: Some(record_id),
            accounts: vec![AccountSummary {
                record_id,
                username: "Steve".to_owned(),
                profile_uuid: Uuid::new_v4(),
                kind: AccountKind::Offline,
                skin_url: None,
                token_expires_at: None,
            }],
        };

        store.save(&index)?;
        let loaded = store.load()?;
        assert_eq!(loaded.status, AccountLoadStatus::Loaded);
        assert_eq!(loaded.index, index);

        // 含敏感令牌字段的 TOML 必须被拒绝
        let forbidden = r#"
[[accounts]]
record_id = "550e8400-e29b-41d4-a716-446655440000"
username = "Leaky"
profile_uuid = "5627dd98-e6be-3c21-b8a8-e92344183641"
access_token = "should-never-be-in-toml"
[accounts.kind]
kind = "microsoft"
"#;
        let err = AccountsIndex::from_toml_str(forbidden);
        assert!(matches!(err, Err(CoreError::InvalidConfig { .. })));
        Ok(())
    }
}
