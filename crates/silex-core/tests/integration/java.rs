//! Java 探测、模型校验与版本解析集成单元测试。

use std::path::PathBuf;
use std::time::{Duration, Instant};

use silex_core::error::CoreError;
use silex_core::java::{
    DEFAULT_JAVA_INSPECT_TIMEOUT, JavaArch, JavaInstallation, JavaReleaseInfo,
    deduplicate_and_sort, inspect_java_executable, inspect_java_executable_with_timeout,
    parse_java_major_version, parse_java_version_output, parse_release_file_content,
    required_java_major_for_version, select_java_for_version,
};

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn make_java(path: &str, major: u32, raw: &str, arch: JavaArch) -> JavaInstallation {
    JavaInstallation {
        executable: PathBuf::from(path),
        raw_version: raw.to_owned(),
        major_version: major,
        vendor: Some("Eclipse Adoptium".to_owned()),
        arch,
    }
}

fn sample_java(major: u32, raw: &str) -> JavaInstallation {
    make_java("java", major, raw, JavaArch::X64)
}

#[test]
fn maps_required_java_major_defaults_to_8() {
    assert_eq!(required_java_major_for_version(None), 8);
    assert_eq!(required_java_major_for_version(Some(8)), 8);
    assert_eq!(required_java_major_for_version(Some(17)), 17);
    assert_eq!(required_java_major_for_version(Some(21)), 21);
}

#[test]
fn deduplicates_and_sorts_by_major_arch_version_and_path() {
    let host = JavaArch::current_host();
    let non_host = if host == JavaArch::X64 {
        JavaArch::X86
    } else {
        JavaArch::X64
    };

    let input = vec![
        make_java("/opt/java/8/bin/java", 8, "1.8.0_402", host),
        make_java("/opt/java/21-nonhost/bin/java", 21, "21.0.5", non_host),
        make_java("/opt/java/21-b/bin/java", 21, "21.0.4", host),
        make_java("/opt/java/21-a/bin/java", 21, "21.0.4", host),
        make_java("/opt/java/21-a/bin/java", 21, "21.0.4", host),
        make_java("/opt/java/21-new/bin/java", 21, "21.0.5", host),
        make_java("/opt/java/17/bin/java", 17, "17.0.12", host),
    ];

    let sorted = deduplicate_and_sort(input);
    let paths: Vec<&str> = sorted
        .iter()
        .filter_map(|item| item.executable.to_str())
        .collect();

    assert_eq!(
        paths,
        vec![
            "/opt/java/21-new/bin/java",
            "/opt/java/21-a/bin/java",
            "/opt/java/21-b/bin/java",
            "/opt/java/21-nonhost/bin/java",
            "/opt/java/17/bin/java",
            "/opt/java/8/bin/java",
        ]
    );
}

#[cfg(windows)]
#[test]
fn deduplicates_windows_paths_case_insensitively() {
    let host = JavaArch::current_host();
    let input = vec![
        make_java(
            r"C:\Program Files\Java\jdk-21\bin\java.exe",
            21,
            "21.0.4",
            host,
        ),
        make_java(
            r"c:/program files/java/jdk-21/bin/java.exe",
            21,
            "21.0.4",
            host,
        ),
    ];

    let sorted = deduplicate_and_sort(input);
    assert_eq!(sorted.len(), 1);
}

#[test]
fn selects_java_for_mc_1_8_9_strictly_requiring_java_8() {
    let host = JavaArch::current_host();
    let only_modern = vec![
        make_java("/jdks/17/bin/java", 17, "17.0.12", host),
        make_java("/jdks/21/bin/java", 21, "21.0.4", host),
    ];

    assert!(matches!(
        select_java_for_version(&only_modern, 8),
        Err(CoreError::JavaVersionMismatch {
            required: 8,
            found: 21
        })
    ));

    let with_java8 = vec![
        make_java("/jdks/8/bin/java", 8, "1.8.0_402", host),
        make_java("/jdks/17/bin/java", 17, "17.0.12", host),
        make_java("/jdks/21/bin/java", 21, "21.0.4", host),
    ];

    let selected = select_java_for_version(&with_java8, 8);
    assert!(selected.is_ok());
    if let Ok(java) = selected {
        assert_eq!(java.major_version, 8);
    }
}

#[test]
fn selects_java_for_mc_1_17_to_1_20_4_with_controlled_fallback() {
    let host = JavaArch::current_host();

    // 有 Java 17 时优先精确匹配 Java 17
    let with_17_and_21 = vec![
        make_java("/jdks/17/bin/java", 17, "17.0.12", host),
        make_java("/jdks/21/bin/java", 21, "21.0.4", host),
    ];
    let exact = select_java_for_version(&with_17_and_21, 17);
    assert!(exact.is_ok());
    if let Ok(java) = exact {
        assert_eq!(java.major_version, 17);
    }

    // 无 Java 17 但有 21 和 22 时，选择最小兼容高版本（21）
    let only_higher = vec![
        make_java("/jdks/22/bin/java", 22, "22.0.1", host),
        make_java("/jdks/21/bin/java", 21, "21.0.4", host),
    ];
    let fallback = select_java_for_version(&only_higher, 17);
    assert!(fallback.is_ok());
    if let Ok(java) = fallback {
        assert_eq!(java.major_version, 21);
    }

    // 仅有 Java 8 时拒绝
    let only_8 = vec![make_java("/jdks/8/bin/java", 8, "1.8.0_402", host)];
    assert!(matches!(
        select_java_for_version(&only_8, 17),
        Err(CoreError::JavaVersionMismatch {
            required: 17,
            found: 8
        })
    ));
}

#[test]
fn selects_java_for_mc_1_21_and_rejects_empty_list() {
    let host = JavaArch::current_host();

    // 仅有 Java 17 时拒绝 Java 21 要求
    let only_17 = vec![make_java("/jdks/17/bin/java", 17, "17.0.12", host)];
    assert!(matches!(
        select_java_for_version(&only_17, 21),
        Err(CoreError::JavaVersionMismatch {
            required: 21,
            found: 17
        })
    ));

    // 有 Java 21 时精确选中 21
    let with_21 = vec![
        make_java("/jdks/17/bin/java", 17, "17.0.12", host),
        make_java("/jdks/21/bin/java", 21, "21.0.4", host),
    ];
    let selected = select_java_for_version(&with_21, 21);
    assert!(selected.is_ok());
    if let Ok(java) = selected {
        assert_eq!(java.major_version, 21);
    }

    // 空列表时拒绝且 found = 0
    assert!(matches!(
        select_java_for_version(&[], 21),
        Err(CoreError::JavaVersionMismatch {
            required: 21,
            found: 0
        })
    ));
}

#[test]
fn sorts_same_major_versions_numerically_and_prefers_stable_releases() {
    let host = JavaArch::current_host();

    let java21_cases = vec![
        make_java("/jdks/21-ea/bin/java", 21, "21.0.0-ea+5", host),
        make_java("/jdks/21-rc/bin/java", 21, "21.0.0-rc.10", host),
        make_java("/jdks/21-rc2/bin/java", 21, "21.0.0-rc.2", host),
        make_java("/jdks/21-0-9/bin/java", 21, "21.0.9", host),
        make_java("/jdks/21-0-10/bin/java", 21, "21.0.10", host),
        make_java("/jdks/21-b7/bin/java", 21, "21.0.4+7", host),
        make_java("/jdks/21-b10/bin/java", 21, "21.0.4+10", host),
        make_java("/jdks/21-stable/bin/java", 21, "21", host),
    ];

    let sorted_21 = deduplicate_and_sort(java21_cases.clone());
    let versions_21: Vec<&str> = sorted_21
        .iter()
        .map(|item| item.raw_version.as_str())
        .collect();
    assert_eq!(
        versions_21,
        vec![
            "21.0.10",
            "21.0.9",
            "21.0.4+10",
            "21.0.4+7",
            "21",
            "21.0.0-rc.10",
            "21.0.0-rc.2",
            "21.0.0-ea+5",
        ]
    );

    let selected_21 = select_java_for_version(&java21_cases, 21);
    assert!(selected_21.is_ok());
    if let Ok(java) = selected_21 {
        assert_eq!(java.raw_version, "21.0.10");
    }

    // 验证稳定版优先于预发布版（即使预发布版在输入顺序中更靠前）
    let stable_vs_pre = vec![
        make_java("/jdks/21-pre/bin/java", 21, "21.0.0-alpha", host),
        make_java("/jdks/21-rel/bin/java", 21, "21.0.0", host),
    ];
    let selected_stable = select_java_for_version(&stable_vs_pre, 21);
    assert!(selected_stable.is_ok());
    if let Ok(java) = selected_stable {
        assert_eq!(java.raw_version, "21.0.0");
    }

    // 验证 Java 8 更新号（1.8.0_402 > 1.8.0_92）及构建号（-b12 > -b06）
    let java8_cases = vec![
        make_java("/jdks/8-92/bin/java", 8, "1.8.0_92", host),
        make_java("/jdks/8-402-b06/bin/java", 8, "1.8.0_402-b06", host),
        make_java("/jdks/8-402-b12/bin/java", 8, "1.8.0_402-b12", host),
    ];
    let sorted_8 = deduplicate_and_sort(java8_cases.clone());
    assert_eq!(
        sorted_8
            .iter()
            .map(|item| item.raw_version.as_str())
            .collect::<Vec<_>>(),
        vec!["1.8.0_402-b12", "1.8.0_402-b06", "1.8.0_92"]
    );
    let selected_8 = select_java_for_version(&java8_cases, 8);
    assert!(selected_8.is_ok());
    if let Ok(java) = selected_8 {
        assert_eq!(java.raw_version, "1.8.0_402-b12");
    }

    // 验证 Java 17 补丁号（17.0.12 > 17.0.2）
    let java17_cases = vec![
        make_java("/jdks/17-2/bin/java", 17, "17.0.2", host),
        make_java("/jdks/17-12/bin/java", 17, "17.0.12", host),
    ];
    let sorted_17 = deduplicate_and_sort(java17_cases.clone());
    assert_eq!(
        sorted_17
            .iter()
            .map(|item| item.raw_version.as_str())
            .collect::<Vec<_>>(),
        vec!["17.0.12", "17.0.2"]
    );
    let selected_17 = select_java_for_version(&java17_cases, 17);
    assert!(selected_17.is_ok());
    if let Ok(java) = selected_17 {
        assert_eq!(java.raw_version, "17.0.12");
    }
}

#[test]
fn inspect_java_executable_times_out_on_hanging_process() {
    assert_eq!(DEFAULT_JAVA_INSPECT_TIMEOUT, Duration::from_secs(5));

    let base =
        std::env::temp_dir().join(format!("silex-java-timeout-test-{}", uuid::Uuid::new_v4()));
    let _guard = TempDirGuard(base.clone());
    let bin_dir = base.join("bin");
    let created = std::fs::create_dir_all(&bin_dir);
    assert!(created.is_ok());

    #[cfg(windows)]
    let script_path = {
        let path = bin_dir.join("java.cmd");
        let written = std::fs::write(&path, "@echo off\r\n:loop\r\ngoto loop\r\n");
        assert!(written.is_ok());
        path
    };

    #[cfg(unix)]
    let script_path = {
        use std::os::unix::fs::PermissionsExt;
        let path = bin_dir.join("java");
        let written = std::fs::write(&path, "#!/bin/sh\nsleep 30\n");
        assert!(written.is_ok());
        let perms = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
        assert!(perms.is_ok());
        path
    };

    let started = Instant::now();
    let result = inspect_java_executable_with_timeout(&script_path, Duration::from_millis(200));
    let elapsed = started.elapsed();

    assert_eq!(result, None);
    assert!(elapsed < Duration::from_secs(2));
}

#[test]
fn validates_strict_java8_and_forward_modern_compatibility() {
    let java8 = sample_java(8, "1.8.0_402");
    let java17 = sample_java(17, "17.0.12");
    let java21 = sample_java(21, "21.0.4");

    assert!(java8.is_compatible_with(8));
    assert!(java8.ensure_compatible_with(8).is_ok());
    assert!(!java17.is_compatible_with(8));
    assert!(!java21.is_compatible_with(8));
    assert!(matches!(
        java21.ensure_compatible_with(8),
        Err(CoreError::JavaVersionMismatch {
            required: 8,
            found: 21
        })
    ));

    assert!(!java8.is_compatible_with(17));
    assert!(java17.is_compatible_with(17));
    assert!(java21.is_compatible_with(17));
    assert!(!java17.is_compatible_with(21));
    assert!(java21.is_compatible_with(21));
}

#[test]
fn parses_legacy_and_modern_java_versions() {
    assert_eq!(parse_java_major_version("1.8.0_402"), Some(8));
    assert_eq!(parse_java_major_version("\"1.8.0_392\""), Some(8));
    assert_eq!(parse_java_major_version("17.0.12+7"), Some(17));
    assert_eq!(parse_java_major_version("21"), Some(21));
    assert_eq!(parse_java_major_version("invalid"), None);
}

#[test]
fn parses_release_files_for_java8_17_21_and_architectures() {
    let java8_release = r#"
JAVA_VERSION="1.8.0_402"
OS_NAME="Windows"
OS_ARCH="i586"
IMPLEMENTOR="Oracle Corporation"
"#;
    assert_eq!(
        parse_release_file_content(java8_release),
        Some(JavaReleaseInfo {
            raw_version: "1.8.0_402".to_owned(),
            major_version: 8,
            vendor: Some("Oracle Corporation".to_owned()),
            arch: JavaArch::X86,
        })
    );

    let java17_release = r#"
IMPLEMENTOR="Eclipse Adoptium"
JAVA_VERSION="17.0.12"
OS_ARCH="amd64"
"#;
    assert_eq!(
        parse_release_file_content(java17_release),
        Some(JavaReleaseInfo {
            raw_version: "17.0.12".to_owned(),
            major_version: 17,
            vendor: Some("Eclipse Adoptium".to_owned()),
            arch: JavaArch::X64,
        })
    );

    let java21_arm = r#"
IMPLEMENTOR="Microsoft"
JAVA_VERSION="21.0.4"
OS_ARCH="aarch64"
"#;
    assert_eq!(
        parse_release_file_content(java21_arm),
        Some(JavaReleaseInfo {
            raw_version: "21.0.4".to_owned(),
            major_version: 21,
            vendor: Some("Microsoft".to_owned()),
            arch: JavaArch::Arm64,
        })
    );

    assert_eq!(parse_release_file_content("OS_ARCH=\"amd64\""), None);
}

#[test]
fn parses_java_version_command_outputs() {
    let temurin_21 = r#"openjdk version "21.0.4" 2024-07-16 LTS
OpenJDK Runtime Environment Temurin-21.0.4+7 (build 21.0.4+7-LTS)
OpenJDK 64-Bit Server VM Temurin-21.0.4+7 (build 21.0.4+7-LTS, mixed mode, sharing)"#;
    assert_eq!(
        parse_java_version_output(temurin_21),
        Some(JavaReleaseInfo {
            raw_version: "21.0.4".to_owned(),
            major_version: 21,
            vendor: Some("Eclipse Adoptium".to_owned()),
            arch: JavaArch::X64,
        })
    );

    let oracle_8 = r#"java version "1.8.0_402"
Java(TM) SE Runtime Environment (build 1.8.0_402-b06)
Java HotSpot(TM) Client VM (build 25.402-b06, mixed mode, 32-Bit)"#;
    assert_eq!(
        parse_java_version_output(oracle_8),
        Some(JavaReleaseInfo {
            raw_version: "1.8.0_402".to_owned(),
            major_version: 8,
            vendor: Some("Oracle".to_owned()),
            arch: JavaArch::X86,
        })
    );

    let zulu_arm64 = r#"openjdk version "17.0.11" 2024-04-16 LTS
OpenJDK Runtime Environment Zulu17.50+19-CA (build 17.0.11+9-LTS)
OpenJDK 64-Bit Server VM Zulu17.50+19-CA (aarch64)"#;
    assert_eq!(
        parse_java_version_output(zulu_arm64),
        Some(JavaReleaseInfo {
            raw_version: "17.0.11".to_owned(),
            major_version: 17,
            vendor: Some("Azul Systems".to_owned()),
            arch: JavaArch::Arm64,
        })
    );

    assert_eq!(parse_java_version_output("not a java output"), None);
}

#[test]
fn inspects_java_executable_preferring_release_file() {
    let base =
        std::env::temp_dir().join(format!("silex-java-release-test-{}", uuid::Uuid::new_v4()));
    let bin_dir = base.join("bin");
    let fake_exe = bin_dir.join(if cfg!(windows) { "java.exe" } else { "java" });
    let release_file = base.join("release");

    let created = std::fs::create_dir_all(&bin_dir)
        .and_then(|()| std::fs::write(&fake_exe, b""))
        .and_then(|()| {
            std::fs::write(
                &release_file,
                "JAVA_VERSION=\"21.0.5\"\nOS_ARCH=\"amd64\"\nIMPLEMENTOR=\"Eclipse Adoptium\"\n",
            )
        });
    assert!(created.is_ok());

    let inspected = inspect_java_executable(&fake_exe);
    let _ = std::fs::remove_dir_all(&base);

    assert_eq!(
        inspected,
        Some(JavaInstallation {
            executable: fake_exe,
            raw_version: "21.0.5".to_owned(),
            major_version: 21,
            vendor: Some("Eclipse Adoptium".to_owned()),
            arch: JavaArch::X64,
        })
    );
}

#[test]
fn scans_and_removes_managed_runtimes_and_ignores_staging() {
    use silex_core::java::{
        find_java_executable_in_dir, is_managed_runtime_path, remove_managed_runtime,
        scan_managed_runtimes,
    };

    let root = TempDirGuard(
        std::env::temp_dir().join(format!("silex-managed-java-test-{}", uuid::Uuid::new_v4())),
    );
    let exe_name = if cfg!(windows) { "java.exe" } else { "java" };

    // 1. Standard layout: java-25-adoptium/bin/java(.exe)
    let j25 = root.0.join("java-25-adoptium");
    let j25_exe = j25.join("bin").join(exe_name);
    assert!(std::fs::create_dir_all(j25.join("bin")).is_ok());
    assert!(std::fs::write(&j25_exe, b"").is_ok());
    assert!(
        std::fs::write(
            j25.join("release"),
            "JAVA_VERSION=\"25.0.1\"\nOS_ARCH=\"amd64\"\nIMPLEMENTOR=\"Eclipse Adoptium\"\n",
        )
        .is_ok()
    );

    // 2. macOS bundle layout: java-21-zulu/Contents/Home/bin/java(.exe)
    let j21 = root.0.join("java-21-zulu");
    let j21_home = j21.join("Contents").join("Home");
    let j21_exe = j21_home.join("bin").join(exe_name);
    assert!(std::fs::create_dir_all(j21_home.join("bin")).is_ok());
    assert!(std::fs::write(&j21_exe, b"").is_ok());
    assert!(
        std::fs::write(
            j21_home.join("release"),
            "JAVA_VERSION=\"21.0.6\"\nOS_ARCH=\"amd64\"\nIMPLEMENTOR=\"Azul Systems\"\n",
        )
        .is_ok()
    );

    // 3. Staging dir must be ignored
    let staging = root.0.join("java-17-mojang.staging");
    assert!(std::fs::create_dir_all(staging.join("bin")).is_ok());
    assert!(std::fs::write(staging.join("bin").join(exe_name), b"").is_ok());
    assert!(
        std::fs::write(
            staging.join("release"),
            "JAVA_VERSION=\"17.0.12\"\nOS_ARCH=\"amd64\"\n",
        )
        .is_ok()
    );

    assert_eq!(find_java_executable_in_dir(&j25), Some(j25_exe.clone()));
    assert_eq!(find_java_executable_in_dir(&j21), Some(j21_exe.clone()));

    let scanned = scan_managed_runtimes(&root.0);
    assert_eq!(scanned.len(), 2);
    assert_eq!(scanned[0].major_version, 25);
    assert_eq!(scanned[1].major_version, 21);

    assert!(is_managed_runtime_path(&root.0, &j25_exe));
    let removed = remove_managed_runtime(&root.0, &j25_exe);
    assert!(matches!(removed, Ok(true)));
    assert!(!j25.exists());
    assert!(j21.exists());
}

#[test]
fn resolves_java_runtime_source_order() {
    use silex_core::java::{
        JavaRuntimeSource, recommended_downloadable_javas, resolve_source_order,
    };

    let majors: Vec<u32> = recommended_downloadable_javas()
        .iter()
        .map(|s| s.major_version)
        .collect();
    assert_eq!(majors, vec![25, 21, 17, 8]);

    let order_25 = resolve_source_order(25, JavaRuntimeSource::Auto);
    assert_eq!(order_25.first(), Some(&JavaRuntimeSource::Adoptium));
    assert!(order_25.contains(&JavaRuntimeSource::AzulZulu));

    assert_eq!(
        resolve_source_order(21, JavaRuntimeSource::AzulZulu),
        vec![JavaRuntimeSource::AzulZulu]
    );
}
