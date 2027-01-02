//! 基于 `docs/README.md` 触发器的文档同步提醒器（非阻断）。
//!
//! 根据 Git 暂存区或指定基准分支的变更路径，提示可能需要同提交更新的工程文档，
//! 将“同提交文档同步”契约从纯人工记忆升级为自动提醒。

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

/// 单条文档同步建议。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocSyncHint {
    /// 建议核对或更新的文档相对路径。
    pub doc_path: &'static str,
    /// 触发该提醒的领域说明。
    pub reason: &'static str,
    /// 命中触发规则的变更文件列表。
    pub matched_files: Vec<String>,
}

struct DocTrigger {
    doc_path: &'static str,
    reason: &'static str,
    prefixes: &'static [&'static str],
}

/// 与 `docs/README.md` 更新触发器保持一致的路径映射表。
const DOC_TRIGGERS: &[DocTrigger] = &[
    DocTrigger {
        doc_path: "docs/reference/specs/auth-and-keyring.md",
        reason: "账号编排、认证或凭据存储域发生变更",
        prefixes: &["crates/silex-core/src/auth/"],
    },
    DocTrigger {
        doc_path: "docs/reference/specs/download-and-mirrors.md",
        reason: "下载管线、镜像源或 Loader 安装域发生变更",
        prefixes: &[
            "crates/silex-core/src/net/",
            "crates/silex-core/src/loader/",
            "crates/silex-core/src/minecraft/",
        ],
    },
    DocTrigger {
        doc_path: "docs/reference/specs/launch-and-isolation.md",
        reason: "实例隔离、Java 探测、启动注入或日志脱敏域发生变更",
        prefixes: &[
            "crates/silex-core/src/instance/",
            "crates/silex-core/src/java/",
            "crates/silex-core/src/launch/",
            "crates/silex-core/src/sys/sanitizer",
        ],
    },
    DocTrigger {
        doc_path: "docs/reference/specs/content-and-cache.md",
        reason: "CAS 硬链接存储、远程缓存、Modrinth、MCMOD 或整合包域发生变更",
        prefixes: &["crates/silex-content/src/"],
    },
    DocTrigger {
        doc_path: "docs/reference/specs/skin-and-wardrobe.md",
        reason: "3D 皮肤软光栅、盔甲资产、离线皮肤服务或衣柜域发生变更",
        prefixes: &[
            "crates/silex-skin/src/",
            "crates/silex-core/src/skin/",
            "crates/silex-core/src/launch/offline_skin/",
            "crates/silex-app/src/ui/skin_viewport/",
            "crates/silex-app/src/features/wardrobe/",
        ],
    },
    DocTrigger {
        doc_path: "docs/reference/specs/ui-design.md",
        reason: "GPUI 视觉组件、壳层或窗口策略发生变更",
        prefixes: &["crates/silex-app/src/ui/", "crates/silex-app/src/shell/"],
    },
    DocTrigger {
        doc_path: "docs/reference/architecture.md",
        reason: "工作区依赖、架构拓扑或桥接基础设施发生变更",
        prefixes: &[
            "Cargo.toml",
            "xtask/src/rules.rs",
            "crates/silex-app/src/infra/",
        ],
    },
    DocTrigger {
        doc_path: "docs/guides/development.md",
        reason: "CI 流水线、任务入口或打包发布配置发生变更",
        prefixes: &[
            ".github/workflows/",
            "justfile",
            "packaging/",
            "release-plz.toml",
            "cliff.toml",
        ],
    },
];

/// 根据变更路径列表计算尚未同步的文档提醒清单。
#[must_use]
pub fn suggest_doc_updates(changed_paths: &[&str]) -> Vec<DocSyncHint> {
    let normalized: Vec<String> = changed_paths.iter().map(|p| p.replace('\\', "/")).collect();
    let changed_set: BTreeSet<&str> = normalized.iter().map(String::as_str).collect();

    let mut hints = Vec::new();
    for trigger in DOC_TRIGGERS {
        if changed_set.contains(trigger.doc_path) {
            continue;
        }
        let matched: Vec<String> = normalized
            .iter()
            .filter(|path| {
                trigger
                    .prefixes
                    .iter()
                    .any(|prefix| path.starts_with(prefix))
            })
            .cloned()
            .collect();
        if !matched.is_empty() {
            hints.push(DocSyncHint {
                doc_path: trigger.doc_path,
                reason: trigger.reason,
                matched_files: matched,
            });
        }
    }
    hints
}

/// 读取 Git 变更文件列表并生成文档同步建议。
///
/// - 指定 `base_ref` 时对比 `<base_ref>...HEAD`；
/// - 未指定时优先检查暂存区（`git diff --cached`），若暂存区为空则回退工作区（`git diff`）。
pub fn run_doc_sync(repo_root: &Path, base_ref: Option<&str>) -> Result<Vec<DocSyncHint>, String> {
    let files = if let Some(base) = base_ref {
        let range = format!("{base}...HEAD");
        git_diff_names(
            repo_root,
            &["diff", "--name-only", "--diff-filter=ACMR", &range],
        )?
    } else {
        let staged = git_diff_names(
            repo_root,
            &["diff", "--cached", "--name-only", "--diff-filter=ACMR"],
        )?;
        if staged.is_empty() {
            git_diff_names(repo_root, &["diff", "--name-only", "--diff-filter=ACMR"])?
        } else {
            staged
        }
    };

    let refs: Vec<&str> = files.iter().map(String::as_str).collect();
    Ok(suggest_doc_updates(&refs))
}

fn git_diff_names(repo_root: &Path, args: &[&str]) -> Result<Vec<String>, String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo_root)
        .output()
        .map_err(|err| format!("执行 git {:?} 失败：{err}", args))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("git {:?} 返回非零状态：{}", args, stderr.trim()));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}
