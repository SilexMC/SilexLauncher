//! 进程级按实例目录粒度的互斥锁注册表，防止跨 `InstanceManager` 实例并发写覆盖。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// 全局实例目录锁表。
static INSTANCE_LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();

/// 在持有指定实例目录互斥锁期间执行闭包。
///
/// 即使先前持锁线程发生 panic，也会通过 `into_inner` 安全恢复；当最后一个持有者离开时自动清理条目。
pub(super) fn with_instance_lock<T>(instance_dir: &Path, f: impl FnOnce() -> T) -> T {
    let key = normalize_lock_key(instance_dir);
    let registry = INSTANCE_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let entry_lock = {
        let mut map = registry.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(
            map.entry(key.clone())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    };

    let result = {
        let _guard = entry_lock.lock().unwrap_or_else(PoisonError::into_inner);
        f()
    };

    let mut map = registry.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(existing) = map.get(&key)
        && Arc::ptr_eq(existing, &entry_lock)
        && Arc::strong_count(existing) == 2
    {
        map.remove(&key);
    }

    result
}

/// 归一化实例目录路径作为锁表键（Windows 下统一小写，兼容目录不存在时的父目录规范化）。
fn normalize_lock_key(instance_dir: &Path) -> PathBuf {
    let resolved = std::fs::canonicalize(instance_dir).unwrap_or_else(|_| {
        match (instance_dir.parent(), instance_dir.file_name()) {
            (Some(parent), Some(name)) => std::fs::canonicalize(parent)
                .map(|p| p.join(name))
                .unwrap_or_else(|_| instance_dir.to_path_buf()),
            _ => instance_dir.to_path_buf(),
        }
    });
    if cfg!(windows) {
        PathBuf::from(resolved.to_string_lossy().to_lowercase())
    } else {
        resolved
    }
}
