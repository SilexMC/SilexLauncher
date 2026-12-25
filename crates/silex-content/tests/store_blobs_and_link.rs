//! Step 04 集成测试：CAS 文件仓库、三合一摘要、只读保护、硬链接原语、`.disabled` 启停与孤儿 GC。

use std::collections::HashSet;
use std::error::Error;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};

use silex_content::store::{
    BlobStore, DISABLED_SUFFIX, LinkMode, compute_hashes_from_bytes, compute_hashes_from_file,
    is_disabled_path, link_blob_to_target, set_readonly, toggle_disabled, unlink_resource,
};
use silex_core::platform::config::StorageLayout;
use uuid::Uuid;

type TestResult = Result<(), Box<dyn Error>>;

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(label: &str) -> Result<Self, std::io::Error> {
        let path = std::env::temp_dir().join(format!("silex-content-{label}-{}", Uuid::new_v4()));
        fs::create_dir_all(&path)?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        // 清理前先递归解除只读属性，确保 Windows 上临时目录可以完整删除
        fn make_writable_recursive(dir: &Path) {
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        make_writable_recursive(&p);
                    } else {
                        let _ = set_readonly(&p, false);
                    }
                }
            }
        }
        make_writable_recursive(&self.path);
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn triple_hash_matches_known_vectors() {
    let hashes = compute_hashes_from_bytes(b"abc");
    assert_eq!(hashes.size, 3);
    assert_eq!(hashes.sha1, "a9993e364706816aba3e25717850c26c9cd0d89d");
    assert_eq!(
        hashes.sha256,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        hashes.sha512,
        "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
    );
}

#[test]
fn blob_store_deduplicates_and_enforces_readonly_protection() -> TestResult {
    let guard = TempDirGuard::new("dedup-ro")?;
    let layout = StorageLayout::new(guard.path());
    let store = BlobStore::from_layout(&layout);

    let payload = b"silex-fabric-mod-binary-payload-v1";
    let first = store.put_bytes(payload)?;
    assert!(!first.deduplicated);
    assert!(first.path.is_file());

    // 校验分桶路径为 resources/blobs/<sha256[0..2]>/<sha256>
    let expected_bucket = &first.hashes.sha256[..2];
    let expected_path = layout
        .resources_blobs_dir()
        .join(expected_bucket)
        .join(&first.hashes.sha256);
    assert_eq!(first.path, expected_path);
    assert!(store.contains(&first.hashes.sha256)?);

    // 验证只读属性保护生效
    let meta = fs::metadata(&first.path)?;
    assert!(meta.permissions().readonly());
    let write_attempt = OpenOptions::new().write(true).open(&first.path);
    assert!(
        write_attempt.is_err(),
        "readonly blob must reject write open"
    );

    // 重复写入同内容应命中去重
    let second = store.put_bytes(payload)?;
    assert!(second.deduplicated);
    assert_eq!(second.path, first.path);
    assert_eq!(second.hashes, first.hashes);

    // 从本地文件导入同内容同样命中去重且不篡改源文件权限
    let external_file = guard.path().join("external.jar");
    fs::write(&external_file, payload)?;
    let from_file = store.put_file(&external_file)?;
    assert!(from_file.deduplicated);
    assert_eq!(from_file.hashes, compute_hashes_from_file(&external_file)?);
    assert!(!fs::metadata(&external_file)?.permissions().readonly());

    // 非法 SHA-256 应拒绝以防路径穿越
    assert!(store.blob_path("../evil").is_err());
    assert!(store.blob_path("not-hex-64-chars").is_err());
    Ok(())
}

#[test]
fn hard_link_shares_file_identity_and_supports_toggle_and_unlink() -> TestResult {
    let guard = TempDirGuard::new("hardlink")?;
    let layout = StorageLayout::new(guard.path());
    let store = BlobStore::from_layout(&layout);

    let stored = store.put_bytes(b"sodium-mc1.21-0.6.0.jar-bytes")?;

    let mod_target = layout
        .instance_dir("fabric-121")
        .join("mods")
        .join("sodium.jar");
    let mode = link_blob_to_target(&stored.path, &mod_target)?;
    assert_eq!(mode, LinkMode::HardLink);
    assert!(mod_target.is_file());

    // 验证硬链接底层共享同一文件身份
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let blob_meta = fs::metadata(&stored.path)?;
        let target_meta = fs::metadata(&mod_target)?;
        assert_eq!(blob_meta.dev(), target_meta.dev());
        assert_eq!(blob_meta.ino(), target_meta.ino());
    }
    #[cfg(windows)]
    {
        // NTFS 硬链接共享同一 MFT 文件属性：在副本上临时切换只读属性应同步反映到 blob 上
        set_readonly(&mod_target, false)?;
        assert!(
            !fs::metadata(&stored.path)?.permissions().readonly(),
            "NTFS hard links must share file attributes"
        );
        set_readonly(&stored.path, true)?;
        assert!(fs::metadata(&mod_target)?.permissions().readonly());
    }

    // 启用/禁用切换（.disabled 后缀）与幂等性验证
    assert!(!is_disabled_path(&mod_target));
    let disabled_path = toggle_disabled(&mod_target, false)?;
    assert!(is_disabled_path(&disabled_path));
    assert!(disabled_path.to_string_lossy().ends_with(DISABLED_SUFFIX));
    assert!(!mod_target.exists());
    assert!(disabled_path.is_file());

    // 再次禁用应幂等返回同一路径
    let disabled_again = toggle_disabled(&disabled_path, false)?;
    assert_eq!(disabled_again, disabled_path);

    // 重新启用应恢复原名
    let reenabled_path = toggle_disabled(&disabled_path, true)?;
    assert_eq!(reenabled_path, mod_target);
    assert!(reenabled_path.is_file());

    // 安全解除链接后，实例文件消失且底层 blob 仍保持只读保护
    let removed = unlink_resource(&reenabled_path, Some(&stored.path))?;
    assert!(removed);
    assert!(!reenabled_path.exists());
    assert!(stored.path.is_file());
    assert!(fs::metadata(&stored.path)?.permissions().readonly());

    // 重复解除不存在路径返回 false
    let removed_again = unlink_resource(&reenabled_path, Some(&stored.path))?;
    assert!(!removed_again);
    Ok(())
}

#[test]
fn garbage_collection_removes_only_unreferenced_orphans() -> TestResult {
    let guard = TempDirGuard::new("gc")?;
    let layout = StorageLayout::new(guard.path());
    let store = BlobStore::from_layout(&layout);

    let in_use = store.put_bytes(b"in-use-mod-content-12345")?;
    let orphan = store.put_bytes(b"orphan-mod-content-67890-extra")?;

    let mut referenced = HashSet::new();
    referenced.insert(in_use.hashes.sha256.clone());

    let report = store.collect_garbage(&referenced)?;
    assert_eq!(report.scanned_blobs, 2);
    assert_eq!(report.removed_blobs, 1);
    assert_eq!(report.skipped_in_use, 1);
    assert_eq!(report.freed_bytes, orphan.hashes.size);

    assert!(store.contains(&in_use.hashes.sha256)?);
    assert!(!store.contains(&orphan.hashes.sha256)?);
    Ok(())
}
