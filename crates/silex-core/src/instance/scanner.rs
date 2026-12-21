//! 本地已安装 Minecraft 版本/实例目录扫描器与单实例加载器。
//!
//! 扫描标准 `<mc_root>/versions/` 下各子目录中的 `<id>/<id>.json`，直接兼容 PCL2 / HMCL
//! 既有目录布局；单个损坏目录不会中断整体扫描，而是记录在 [`ScanInstancesReport::skipped`] 中。

use std::cmp::Ordering;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use crate::config::IsolationPolicy;
use crate::error::{CoreError, Result};
use crate::instance::model::{InstanceConfig, InstanceSummary};
use crate::minecraft::VersionMetadata;

/// 扫描过程中被跳过或损坏的版本目录记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedInstance {
    /// 被跳过的版本目录名。
    pub dir_name: String,
    /// 被跳过的版本目录完整路径。
    pub path: PathBuf,
    /// 跳过原因的诊断摘要。
    pub reason: String,
}

/// 本地版本目录扫描报告。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScanInstancesReport {
    /// 扫描成功并通过校验的实例列表（按发布时间降序、再按 ID 升序排列）。
    pub instances: Vec<InstanceSummary>,
    /// 缺失元数据、JSON 损坏或覆写配置损坏而被跳过的目录列表。
    pub skipped: Vec<SkippedInstance>,
}

/// 扫描 `<mc_root>/versions/` 下的所有已安装版本/实例。
///
/// 行为约定：
/// - 若 `<mc_root>/versions/` 目录不存在，返回空的 [`ScanInstancesReport`] 而不报错。
/// - 自动忽略 `versions/` 下的普通文件，仅检查直接子目录。
/// - 若子目录缺失 `<id>.json`、`<id>.json` 解析失败，或同目录 `silex-instance.toml`
///   损坏/配置非法，则将该目录记入 [`ScanInstancesReport::skipped`] 并继续扫描其余目录。
/// - 返回结果按 `release_time` 降序（缺失 `release_time` 的版本排在末尾）、再按 `id` 升序排列。
pub fn scan_instances(
    mc_root: &Path,
    global_policy: IsolationPolicy,
) -> Result<ScanInstancesReport> {
    let versions_dir = mc_root.join("versions");
    let entries = match fs::read_dir(&versions_dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            return Ok(ScanInstancesReport::default());
        }
        Err(source) => return Err(io_err(&versions_dir, source)),
    };

    let mut report = ScanInstancesReport::default();

    for entry in entries {
        let entry = entry.map_err(|source| io_err(&versions_dir, source))?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }

        let dir_name = entry.file_name().to_string_lossy().into_owned();
        match load_instance_from_dir(mc_root, &path, &dir_name, global_policy) {
            Ok(summary) => report.instances.push(summary),
            Err(reason) => report.skipped.push(SkippedInstance {
                dir_name,
                path,
                reason,
            }),
        }
    }

    report.instances.sort_by(|a, b| {
        match (&a.release_time, &b.release_time) {
            (Some(ta), Some(tb)) => tb.cmp(ta),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
        .then_with(|| a.id.cmp(&b.id))
    });
    report.skipped.sort_by(|a, b| a.dir_name.cmp(&b.dir_name));

    Ok(report)
}

/// 按指定 `version_id` 加载单个本地已安装版本/实例。
///
/// 会对 `version_id` 执行严格路径安全校验，拒绝空值、`.`、`..` 或包含路径分隔符的输入，
/// 防止目录穿越读取 `<mc_root>/versions/` 以外的文件。
pub fn load_instance(
    mc_root: &Path,
    version_id: &str,
    global_policy: IsolationPolicy,
) -> Result<InstanceSummary> {
    validate_version_id(version_id)?;

    let version_dir = mc_root.join("versions").join(version_id);
    let version_json_path = version_dir.join(format!("{version_id}.json"));
    let metadata = VersionMetadata::load_from_file(&version_json_path)?;
    let config = InstanceConfig::load_from_dir(&version_dir)?;

    build_instance_summary(
        mc_root,
        version_id,
        version_dir,
        version_json_path,
        metadata,
        config,
        global_policy,
    )
}

/// 在扫描阶段尝试从单个版本目录加载实例，失败时返回用于 `skipped` 的诊断文本。
fn load_instance_from_dir(
    mc_root: &Path,
    version_dir: &Path,
    dir_name: &str,
    global_policy: IsolationPolicy,
) -> std::result::Result<InstanceSummary, String> {
    let version_json_path = version_dir.join(format!("{dir_name}.json"));
    if !version_json_path.is_file() {
        return Err(format!("missing version metadata file: {dir_name}.json"));
    }

    let metadata = VersionMetadata::load_from_file(&version_json_path)
        .map_err(|err| format!("failed to parse version metadata: {err}"))?;
    let config = InstanceConfig::load_from_dir(version_dir)
        .map_err(|err| format!("failed to load instance config: {err}"))?;

    build_instance_summary(
        mc_root,
        dir_name,
        version_dir.to_path_buf(),
        version_json_path,
        metadata,
        config,
        global_policy,
    )
    .map_err(|err| format!("failed to resolve instance settings: {err}"))
}

/// 汇总元数据与覆写配置构造 [`InstanceSummary`]。
fn build_instance_summary(
    mc_root: &Path,
    version_id: &str,
    version_dir: PathBuf,
    version_json_path: PathBuf,
    metadata: VersionMetadata,
    config: InstanceConfig,
    global_policy: IsolationPolicy,
) -> Result<InstanceSummary> {
    let resolved = config.resolve(mc_root, version_id, global_policy)?;
    let client_jar_path = version_dir.join(format!("{version_id}.jar"));
    let has_client_jar = client_jar_path.is_file();
    let required_java_major = metadata.required_java_major_version();

    Ok(InstanceSummary {
        id: version_id.to_owned(),
        version_dir,
        version_json_path,
        client_jar_path,
        has_client_jar,
        version_type: metadata.version_type,
        main_class: metadata.main_class,
        inherits_from: metadata.inherits_from,
        required_java_major,
        release_time: metadata.release_time,
        game_dir: resolved.game_dir,
        isolated: resolved.isolated,
        config,
    })
}

/// 校验 `version_id` 仅为单个安全目录名，防止路径穿越。
fn validate_version_id(version_id: &str) -> Result<()> {
    if version_id.trim().is_empty() {
        return Err(CoreError::InvalidConfig {
            detail: "version_id must not be empty".to_owned(),
        });
    }
    if version_id.contains('/') || version_id.contains('\\') || version_id.contains('\0') {
        return Err(CoreError::InvalidConfig {
            detail: format!("version_id contains invalid path characters: {version_id}"),
        });
    }

    let mut components = Path::new(version_id).components();
    let is_single_normal = matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    );
    if !is_single_normal {
        return Err(CoreError::InvalidConfig {
            detail: format!("version_id must be a single normal path segment: {version_id}"),
        });
    }

    Ok(())
}

/// 包装路径相关的标准 I/O 错误。
fn io_err(path: &Path, source: std::io::Error) -> CoreError {
    CoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::model::INSTANCE_CONFIG_FILE_NAME;
    use crate::launch::isolation::InstanceIsolationOverride;
    use crate::minecraft::VersionType;
    use uuid::Uuid;

    /// 临时测试目录 RAII 清理守卫。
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

    fn write_text(path: &Path, content: &str) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|s| io_err(parent, s))?;
        }
        fs::write(path, content).map_err(|s| io_err(path, s))
    }

    #[test]
    fn scan_returns_empty_report_when_versions_dir_missing() -> Result<()> {
        let guard = TempDirGuard::new("scan-empty")?;
        let report = scan_instances(guard.path(), IsolationPolicy::Isolated)?;
        assert!(report.instances.is_empty());
        assert!(report.skipped.is_empty());
        Ok(())
    }

    #[test]
    fn scan_sorts_versions_applies_overrides_and_skips_corrupted_dirs() -> Result<()> {
        let guard = TempDirGuard::new("scan-multi")?;
        let mc_root = guard.path();
        let versions = mc_root.join("versions");

        // 1. 1.8.9（老版元数据，无 javaVersion，含 client jar）
        let v189 = versions.join("1.8.9");
        write_text(
            &v189.join("1.8.9.json"),
            r#"{
                "id": "1.8.9",
                "type": "release",
                "mainClass": "net.minecraft.client.main.Main",
                "releaseTime": "2015-12-09T08:24:23+00:00"
            }"#,
        )?;
        write_text(&v189.join("1.8.9.jar"), "fake-jar")?;

        // 2. 1.21.4（新版元数据，Java 21，带 silex-instance.toml 强制共享覆写）
        let v1214 = versions.join("1.21.4");
        write_text(
            &v1214.join("1.21.4.json"),
            r#"{
                "id": "1.21.4",
                "type": "release",
                "mainClass": "net.minecraft.client.main.Main",
                "javaVersion": { "component": "java-runtime-delta", "majorVersion": 21 },
                "releaseTime": "2024-12-03T10:12:57+00:00"
            }"#,
        )?;
        let override_cfg = InstanceConfig {
            isolation: InstanceIsolationOverride::ForceShared,
            max_memory_mb: Some(4096),
            ..InstanceConfig::default()
        };
        override_cfg.save_to_dir(&v1214)?;

        // 3. 无 releaseTime 的自定义 Mod Loader 版本（应排在有 releaseTime 之后）
        let v_custom = versions.join("fabric-custom");
        write_text(
            &v_custom.join("fabric-custom.json"),
            r#"{
                "id": "fabric-custom",
                "inheritsFrom": "1.21.4",
                "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
                "javaVersion": { "majorVersion": 21 }
            }"#,
        )?;

        // 4. 缺失 json 的空目录
        fs::create_dir_all(versions.join("empty-dir"))
            .map_err(|s| io_err(&versions.join("empty-dir"), s))?;

        // 5. 损坏 json 的目录
        write_text(
            &versions.join("broken-json").join("broken-json.json"),
            "{ not valid json",
        )?;

        // 6. 覆写配置损坏的目录
        let bad_toml_dir = versions.join("broken-toml");
        write_text(
            &bad_toml_dir.join("broken-toml.json"),
            r#"{
                "id": "broken-toml",
                "mainClass": "net.minecraft.client.main.Main"
            }"#,
        )?;
        write_text(
            &bad_toml_dir.join(INSTANCE_CONFIG_FILE_NAME),
            "min_memory_mb = [broken",
        )?;

        // 7. versions 下的普通文件应被静默忽略
        write_text(&versions.join("README.txt"), "ignored")?;

        let report = scan_instances(mc_root, IsolationPolicy::Isolated)?;

        let ids: Vec<&str> = report.instances.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["1.21.4", "1.8.9", "fabric-custom"]);

        let first = &report.instances[0];
        assert_eq!(first.id, "1.21.4");
        assert_eq!(first.required_java_major, 21);
        assert_eq!(first.version_type, Some(VersionType::Release));
        assert!(!first.has_client_jar);
        assert!(!first.isolated);
        assert_eq!(first.game_dir, mc_root);
        assert_eq!(first.config, override_cfg);

        let second = &report.instances[1];
        assert_eq!(second.id, "1.8.9");
        assert_eq!(second.required_java_major, 8);
        assert!(second.has_client_jar);
        assert!(second.isolated);
        assert_eq!(second.game_dir, v189);

        let third = &report.instances[2];
        assert_eq!(third.inherits_from.as_deref(), Some("1.21.4"));
        assert!(third.release_time.is_none());

        let skipped_names: Vec<&str> = report.skipped.iter().map(|s| s.dir_name.as_str()).collect();
        assert_eq!(
            skipped_names,
            vec!["broken-json", "broken-toml", "empty-dir"]
        );
        Ok(())
    }

    #[test]
    fn load_instance_loads_single_version_and_blocks_path_traversal() -> Result<()> {
        let guard = TempDirGuard::new("load-single")?;
        let mc_root = guard.path();
        let v_dir = mc_root.join("versions").join("1.21.4");
        write_text(
            &v_dir.join("1.21.4.json"),
            r#"{
                "id": "1.21.4",
                "type": "release",
                "mainClass": "net.minecraft.client.main.Main",
                "javaVersion": { "majorVersion": 21 }
            }"#,
        )?;

        let loaded = load_instance(mc_root, "1.21.4", IsolationPolicy::Isolated)?;
        assert_eq!(loaded.id, "1.21.4");
        assert_eq!(loaded.required_java_major, 21);
        assert!(loaded.isolated);
        assert_eq!(loaded.game_dir, v_dir);

        for evil in ["../evil", "..\\evil", "..", ".", "", "a/b", "a\\b"] {
            assert!(
                matches!(
                    load_instance(mc_root, evil, IsolationPolicy::Isolated),
                    Err(CoreError::InvalidConfig { .. })
                ),
                "expected path traversal rejection for {evil:?}"
            );
        }
        Ok(())
    }
}
