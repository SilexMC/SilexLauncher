//! Mod Loader 受控 Java 后处理器（Processor）执行框架。
//!
//! 兼容现代 NeoForge / Forge `install_profile.json` 处理器规约：
//! - 仅执行客户端处理器（跳过仅含 `server` 的条目）；
//! - 预期输出 SHA-1 命中即跳过，无需重复拉起 JVM；
//! - Windows 附加 `CREATE_NO_WINDOW` 无黑窗执行，双流经 UTF-8/GB18030 解码与 [`LogSanitizer`] 脱敏；
//! - 执行完成后复核全部预期输出 SHA-1。

mod profile;

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::game::launch::sanitizer::LogSanitizer;
use crate::game::loader::exec::run_monitored_java;
use crate::game::loader::io_err;
use crate::net::{ExpectedHash, HashAlgorithm, hash_file, verify_file};

pub(crate) use profile::{
    BuiltinDataVars, MAX_ARCHIVE_TEXT_BYTES, copy_zip_entry_to_file, extract_embedded_maven_paths,
    join_safe_relative_path, read_zip_entry_string,
};
pub use profile::{
    InstallProfile, ProcessorSpec, ProfileDataValue, expand_processor_token,
    extract_embedded_maven_files, parse_manifest_main_class, read_jar_main_class,
};

use profile::{resolve_data_map, resolve_maven_local_path};

/// 处理器执行阶段事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcessorEvent {
    /// 开始执行某个处理器。
    StepStarted {
        /// 当前序号（1-based）。
        index: usize,
        /// 客户端处理器总数。
        total: usize,
        /// 处理器 Maven 坐标。
        jar: String,
    },
    /// 全部预期输出 SHA-1 已命中，跳过本次执行。
    StepSkipped {
        /// 当前序号（1-based）。
        index: usize,
        /// 客户端处理器总数。
        total: usize,
        /// 处理器 Maven 坐标。
        jar: String,
    },
    /// 处理器执行完毕且输出校验通过。
    StepFinished {
        /// 当前序号（1-based）。
        index: usize,
        /// 客户端处理器总数。
        total: usize,
        /// 处理器 Maven 坐标。
        jar: String,
    },
}

/// 处理器进度回调类型。
pub type ProcessorProgressCallback = Arc<dyn Fn(ProcessorEvent) + Send + Sync>;

/// 执行处理器所需的上下文选项。
#[derive(Debug, Clone)]
pub struct ProcessorRunOptions {
    /// 方案 A 共享资产目录（`<silex_root>/shared`）。
    pub shared_dir: PathBuf,
    /// 安装器 JAR 文件路径。
    pub installer_jar_path: PathBuf,
    /// 处理器临时解包目录（存放 `/data/...` 归档资源）。
    pub work_dir: PathBuf,
    /// 目标 Minecraft 原版客户端 `client.jar` 路径。
    pub minecraft_jar_path: PathBuf,
    /// 目标 Minecraft 原版版本号。
    pub minecraft_version: String,
    /// 已匹配版本的 Java 可执行文件路径。
    pub java_executable: PathBuf,
    /// 输出脱敏器（用于净化失败摘要中的潜在敏感值）。
    pub sanitizer: LogSanitizer,
}

/// 处理器执行总结报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessorExecutionReport {
    /// 实际纳入客户端流程的处理器总数。
    pub total_steps: usize,
    /// 实际拉起子进程执行的处理器数量。
    pub executed_steps: usize,
    /// 因预期输出 SHA-1 全部命中而跳过的处理器数量。
    pub skipped_steps: usize,
}

/// 受控 Java 后处理器执行器。
#[derive(Debug, Clone, Default)]
pub struct ProcessorRunner;

impl ProcessorRunner {
    /// 按序执行 `profile` 中适用于客户端的全部处理器。
    pub async fn run(
        profile: &InstallProfile,
        options: &ProcessorRunOptions,
        cancel: CancellationToken,
        progress: Option<ProcessorProgressCallback>,
    ) -> Result<ProcessorExecutionReport> {
        let libraries_dir = options.shared_dir.join("libraries");
        let installer_file = File::open(&options.installer_jar_path)
            .map_err(|source| io_err(&options.installer_jar_path, source))?;
        let mut archive =
            ZipArchive::new(installer_file).map_err(|err| CoreError::InvalidMetadata {
                detail: format!(
                    "failed to open installer archive '{}': {err}",
                    options.installer_jar_path.display()
                ),
            })?;

        let builtins = BuiltinDataVars {
            minecraft_jar: &options.minecraft_jar_path,
            minecraft_version: &options.minecraft_version,
            shared_dir: &options.shared_dir,
            installer_jar: &options.installer_jar_path,
            libraries_dir: &libraries_dir,
        };
        let data_map = resolve_data_map(profile, &mut archive, &options.work_dir, &builtins)?;

        let client_processors: Vec<&ProcessorSpec> = profile
            .processors
            .iter()
            .filter(|proc_spec| proc_spec.applies_to_client())
            .collect();
        let total_steps = client_processors.len();
        let mut executed_steps = 0usize;
        let mut skipped_steps = 0usize;

        for (idx, proc_spec) in client_processors.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let step_no = idx + 1;

            let expected_outputs = resolve_outputs(proc_spec, &data_map, &libraries_dir)?;
            if !expected_outputs.is_empty() && all_outputs_valid(&expected_outputs).await? {
                skipped_steps += 1;
                emit_event(
                    progress.as_ref(),
                    ProcessorEvent::StepSkipped {
                        index: step_no,
                        total: total_steps,
                        jar: proc_spec.jar.clone(),
                    },
                );
                continue;
            }

            emit_event(
                progress.as_ref(),
                ProcessorEvent::StepStarted {
                    index: step_no,
                    total: total_steps,
                    jar: proc_spec.jar.clone(),
                },
            );

            run_single_processor(proc_spec, &data_map, &libraries_dir, options, &cancel).await?;
            verify_outputs_after_run(&expected_outputs).await?;

            executed_steps += 1;
            emit_event(
                progress.as_ref(),
                ProcessorEvent::StepFinished {
                    index: step_no,
                    total: total_steps,
                    jar: proc_spec.jar.clone(),
                },
            );
        }

        Ok(ProcessorExecutionReport {
            total_steps,
            executed_steps,
            skipped_steps,
        })
    }
}

async fn run_single_processor(
    proc_spec: &ProcessorSpec,
    data_map: &std::collections::BTreeMap<String, String>,
    libraries_dir: &Path,
    options: &ProcessorRunOptions,
    cancel: &CancellationToken,
) -> Result<()> {
    let jar_path = resolve_maven_local_path(&proc_spec.jar, libraries_dir)?;
    if !jar_path.is_file() {
        return Err(CoreError::InvalidMetadata {
            detail: format!("processor jar not found: {}", jar_path.display()),
        });
    }
    let main_class = read_jar_main_class(&jar_path)?;

    let mut cp_entries = vec![jar_path.to_string_lossy().into_owned()];
    for coord in &proc_spec.classpath {
        let cp_path = resolve_maven_local_path(coord, libraries_dir)?;
        if !cp_path.is_file() {
            return Err(CoreError::InvalidMetadata {
                detail: format!(
                    "processor classpath library not found: {}",
                    cp_path.display()
                ),
            });
        }
        cp_entries.push(cp_path.to_string_lossy().into_owned());
    }

    let cp_sep = if cfg!(windows) { ";" } else { ":" };
    let mut cmd_args = vec!["-cp".to_owned(), cp_entries.join(cp_sep), main_class];
    for arg in &proc_spec.args {
        cmd_args.push(expand_processor_token(arg, data_map, libraries_dir)?);
    }

    run_monitored_java(
        &options.java_executable,
        &cmd_args,
        &options.shared_dir,
        &proc_spec.jar,
        &options.sanitizer,
        cancel,
    )
    .await
}

fn resolve_outputs(
    proc_spec: &ProcessorSpec,
    data_map: &std::collections::BTreeMap<String, String>,
    libraries_dir: &Path,
) -> Result<Vec<(PathBuf, String)>> {
    let mut outputs = Vec::with_capacity(proc_spec.outputs.len());
    for (raw_path, raw_sha1) in &proc_spec.outputs {
        let path_str = expand_processor_token(raw_path, data_map, libraries_dir)?;
        let sha1 = expand_processor_token(raw_sha1, data_map, libraries_dir)?
            .trim()
            .to_ascii_lowercase();
        outputs.push((PathBuf::from(path_str), sha1));
    }
    Ok(outputs)
}

async fn all_outputs_valid(outputs: &[(PathBuf, String)]) -> Result<bool> {
    for (path, sha1) in outputs {
        if !path.is_file() {
            return Ok(false);
        }
        if !verify_file(path, None, Some(&ExpectedHash::sha1(sha1))).await? {
            return Ok(false);
        }
    }
    Ok(true)
}

async fn verify_outputs_after_run(outputs: &[(PathBuf, String)]) -> Result<()> {
    for (path, expected_sha1) in outputs {
        if !path.is_file() {
            return Err(CoreError::InvalidMetadata {
                detail: format!("processor expected output missing: {}", path.display()),
            });
        }
        let actual_sha1 = hash_file(path, HashAlgorithm::Sha1).await?;
        if !actual_sha1.eq_ignore_ascii_case(expected_sha1) {
            return Err(CoreError::HashMismatch {
                path: path.clone(),
                expected: expected_sha1.clone(),
                actual: actual_sha1,
            });
        }
    }
    Ok(())
}

fn emit_event(callback: Option<&ProcessorProgressCallback>, event: ProcessorEvent) {
    if let Some(cb) = callback {
        cb(event);
    }
}
