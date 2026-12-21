//! Java 探测、模型校验与版本解析集成单元测试。

use std::path::PathBuf;

use silex_core::error::CoreError;
use silex_core::java::{
    JavaArch, JavaInstallation, JavaReleaseInfo, deduplicate_and_sort, inspect_java_executable,
    parse_java_major_version, parse_java_version_output, parse_release_file_content,
    required_java_major_for_version, select_java_for_version,
};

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
fn validates_minimum_major_version() {
    let java17 = sample_java(17, "17.0.12");
    assert!(java17.ensure_meets_minimum(17).is_ok());
    assert!(matches!(
        java17.ensure_meets_minimum(21),
        Err(CoreError::JavaVersionMismatch {
            required: 21,
            found: 17
        })
    ));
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
