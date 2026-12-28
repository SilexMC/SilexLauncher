//! Unix（macOS / Linux）平台 Java 运行时候选路径扫描。

use std::path::{Path, PathBuf};

/// Linux 与通用 Unix 系统的标准 JVM 安装目录。
const LINUX_JVM_DIRS: &[&str] = &["/usr/lib/jvm", "/usr/lib64/jvm", "/usr/java"];

/// 收集 macOS 与 Linux 常见安装目录中的候选 `java` 可执行文件路径。
pub(crate) fn collect_candidate_executables() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let home_dir = std::env::var_os("HOME").map(PathBuf::from);

    // macOS 标准 JVM 套件目录
    scan_macos_jvm_dir(
        Path::new("/Library/Java/JavaVirtualMachines"),
        &mut candidates,
    );
    if let Some(home) = &home_dir {
        scan_macos_jvm_dir(
            &home.join("Library/Java/JavaVirtualMachines"),
            &mut candidates,
        );
    }

    // Linux 常见系统 JVM 目录
    for dir in LINUX_JVM_DIRS {
        scan_unix_jvm_dir(Path::new(dir), &mut candidates);
    }

    // 用户级 JDK 管理目录（SDKMAN / IntelliJ `.jdks`）
    if let Some(home) = &home_dir {
        scan_unix_jvm_dir(&home.join(".sdkman/candidates/java"), &mut candidates);
        scan_unix_jvm_dir(&home.join(".jdks"), &mut candidates);
    }

    candidates
}

/// 扫描 macOS `JavaVirtualMachines` 目录下的 `.jdk` / `.jre` 套件。
fn scan_macos_jvm_dir(container: &Path, candidates: &mut Vec<PathBuf>) {
    if !container.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(container) else {
        return;
    };
    for entry in entries.flatten() {
        let bundle = entry.path();
        if !bundle.is_dir() {
            continue;
        }
        let bundle_java = bundle.join("Contents/Home/bin/java");
        if bundle_java.is_file() {
            candidates.push(bundle_java);
            continue;
        }
        push_unix_java_from_home(candidates, &bundle);
    }
}

/// 扫描 Unix JVM 容器目录（如 `/usr/lib/jvm`、`~/.sdkman/candidates/java`、`~/.jdks`）。
fn scan_unix_jvm_dir(container: &Path, candidates: &mut Vec<PathBuf>) {
    if !container.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(container) else {
        return;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        if dir.is_dir() {
            push_unix_java_from_home(candidates, &dir);
        }
    }
}

/// 从给定 Java 安装目录查找 `bin/java`（若不存在则回退检查 `jre/bin/java`）。
fn push_unix_java_from_home(candidates: &mut Vec<PathBuf>, home: &Path) {
    let bin_java = home.join("bin/java");
    if bin_java.is_file() {
        candidates.push(bin_java);
        return;
    }
    let jre_java = home.join("jre/bin/java");
    if jre_java.is_file() {
        candidates.push(jre_java);
    }
}
