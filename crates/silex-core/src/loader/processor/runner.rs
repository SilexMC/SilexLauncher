//! Mod Loader 受控 Java 后处理器（Processor）执行框架。
//!
//! 兼容现代 NeoForge / Forge `install_profile.json` 处理器规约：
//! - 仅执行客户端处理器（跳过仅含 `server` 的条目）；
//! - 预期输出 SHA-1 命中即跳过，无需重复拉起 JVM；
//! - 输出路径强制限制在受控目录内，防止任意文件 SHA-1 Oracle；
//! - Windows 附加 `CREATE_NO_WINDOW` 无黑窗执行，双流经 UTF-8/GB18030 解码与 [`LogSanitizer`] 脱敏；
//! - 执行完成后复核全部预期输出 SHA-1。

use std::collections::BTreeMap;
use std::fs::File;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio_util::sync::CancellationToken;
use zip::ZipArchive;

use crate::error::{CoreError, Result};
use crate::loader::common::emit_event;
use crate::loader::exec::{
    DEFAULT_JAVA_EXEC_TIMEOUT, MonitoredJavaSpec, run_monitored_java_with_timeout,
};
use crate::loader::processor::archive::validate_output_path_within_roots;
use crate::loader::processor::profile::{
    BuiltinDataVars, InstallProfile, ProcessorSpec, expand_processor_token, read_jar_main_class,
    resolve_data_map, resolve_maven_local_path,
};
use crate::net::{ExpectedHash, HashAlgorithm, hash_file, verify_file};
use crate::sys::sanitizer::LogSanitizer;

/// 受控 Java 后处理器默认单步执行超时上限。
const DEFAULT_PROCESSOR_TIMEOUT: Duration = DEFAULT_JAVA_EXEC_TIMEOUT;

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

/// 内部零克隆处理器执行上下文（借用调用方已有路径与脱敏器）。
pub(crate) struct ProcessorRunContext<'a> {
    pub shared_dir: &'a Path,
    pub installer_jar_path: &'a Path,
    pub work_dir: &'a Path,
    pub minecraft_jar_path: &'a Path,
    pub minecraft_version: &'a str,
    pub java_executable: &'a Path,
    pub sanitizer: &'a LogSanitizer,
}

/// 阻塞任务共享的路径上下文，通过单次 `Arc` 共享避免循环内重复克隆。
struct RunnerDirs {
    shared_dir: PathBuf,
    installer_jar_path: PathBuf,
    work_dir: PathBuf,
    minecraft_jar_path: PathBuf,
    minecraft_version: String,
    libraries_dir: PathBuf,
}

/// 受控 Java 后处理器执行器。
#[derive(Debug, Clone, Default)]
pub struct ProcessorRunner;

impl ProcessorRunner {
    /// 按序执行 `profile` 中适用于客户端的全部处理器（使用 [`DEFAULT_PROCESSOR_TIMEOUT`]）。
    pub async fn run(
        profile: &InstallProfile,
        options: &ProcessorRunOptions,
        cancel: CancellationToken,
        progress: Option<ProcessorProgressCallback>,
    ) -> Result<ProcessorExecutionReport> {
        Self::run_with_timeout(
            profile,
            options,
            DEFAULT_PROCESSOR_TIMEOUT,
            cancel,
            progress,
        )
        .await
    }

    /// 按序执行 `profile` 中适用于客户端的全部处理器，并施加单步执行超时上限。
    pub async fn run_with_timeout(
        profile: &InstallProfile,
        options: &ProcessorRunOptions,
        timeout: Duration,
        cancel: CancellationToken,
        progress: Option<ProcessorProgressCallback>,
    ) -> Result<ProcessorExecutionReport> {
        let ctx = ProcessorRunContext {
            shared_dir: &options.shared_dir,
            installer_jar_path: &options.installer_jar_path,
            work_dir: &options.work_dir,
            minecraft_jar_path: &options.minecraft_jar_path,
            minecraft_version: &options.minecraft_version,
            java_executable: &options.java_executable,
            sanitizer: &options.sanitizer,
        };
        Self::run_with_context(Arc::new(profile.clone()), ctx, timeout, cancel, progress).await
    }

    /// 内部入口：直接接管 `InstallProfile` 所有权并借用上下文路径，避免重复克隆。
    pub(crate) async fn run_owned(
        profile: InstallProfile,
        ctx: ProcessorRunContext<'_>,
        cancel: CancellationToken,
        progress: Option<ProcessorProgressCallback>,
    ) -> Result<ProcessorExecutionReport> {
        Self::run_with_context(
            Arc::new(profile),
            ctx,
            DEFAULT_PROCESSOR_TIMEOUT,
            cancel,
            progress,
        )
        .await
    }

    async fn run_with_context(
        profile: Arc<InstallProfile>,
        ctx: ProcessorRunContext<'_>,
        timeout: Duration,
        cancel: CancellationToken,
        progress: Option<ProcessorProgressCallback>,
    ) -> Result<ProcessorExecutionReport> {
        let dirs = Arc::new(RunnerDirs {
            shared_dir: ctx.shared_dir.to_path_buf(),
            installer_jar_path: ctx.installer_jar_path.to_path_buf(),
            work_dir: ctx.work_dir.to_path_buf(),
            minecraft_jar_path: ctx.minecraft_jar_path.to_path_buf(),
            minecraft_version: ctx.minecraft_version.to_owned(),
            libraries_dir: ctx.shared_dir.join("libraries"),
        });
        let data_map = Arc::new(resolve_data_map_blocking(&profile, &dirs).await?);

        let client_indices: Vec<usize> = profile
            .processors
            .iter()
            .enumerate()
            .filter_map(|(i, proc_spec)| proc_spec.applies_to_client().then_some(i))
            .collect();
        let total_steps = client_indices.len();
        let mut executed_steps = 0usize;
        let mut skipped_steps = 0usize;

        for (step_idx, proc_idx) in client_indices.into_iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(CoreError::Cancelled);
            }
            let step_no = step_idx + 1;
            let proc_jar = &profile.processors[proc_idx].jar;

            let profile_for_out = Arc::clone(&profile);
            let data_for_out = Arc::clone(&data_map);
            let dirs_for_out = Arc::clone(&dirs);
            let expected_outputs = tokio::task::spawn_blocking(move || {
                resolve_outputs(
                    &profile_for_out.processors[proc_idx],
                    &data_for_out,
                    &dirs_for_out.libraries_dir,
                    &dirs_for_out.shared_dir,
                    &dirs_for_out.work_dir,
                )
            })
            .await
            .map_err(|err| CoreError::join_io(ctx.shared_dir, &err))??;

            if !expected_outputs.is_empty() && all_outputs_valid(&expected_outputs).await? {
                skipped_steps += 1;
                emit_event(
                    progress.as_ref(),
                    ProcessorEvent::StepSkipped {
                        index: step_no,
                        total: total_steps,
                        jar: proc_jar.clone(),
                    },
                );
                continue;
            }

            emit_event(
                progress.as_ref(),
                ProcessorEvent::StepStarted {
                    index: step_no,
                    total: total_steps,
                    jar: proc_jar.clone(),
                },
            );

            run_single_processor(SingleProcessorArgs {
                profile: &profile,
                proc_idx,
                data_map: &data_map,
                dirs: &dirs,
                ctx: &ctx,
                timeout,
                cancel: &cancel,
            })
            .await?;
            verify_outputs_after_run(expected_outputs).await?;

            executed_steps += 1;
            emit_event(
                progress.as_ref(),
                ProcessorEvent::StepFinished {
                    index: step_no,
                    total: total_steps,
                    jar: proc_jar.clone(),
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

async fn resolve_data_map_blocking(
    profile: &Arc<InstallProfile>,
    dirs: &Arc<RunnerDirs>,
) -> Result<BTreeMap<String, String>> {
    let profile_arc = Arc::clone(profile);
    let dirs_arc = Arc::clone(dirs);
    tokio::task::spawn_blocking(move || {
        let installer_file = File::open(&dirs_arc.installer_jar_path)
            .map_err(|source| CoreError::io(&dirs_arc.installer_jar_path, source))?;
        let mut archive =
            ZipArchive::new(installer_file).map_err(|err| CoreError::InvalidMetadata {
                detail: format!(
                    "failed to open installer archive '{}': {err}",
                    dirs_arc.installer_jar_path.display()
                ),
            })?;
        let builtins = BuiltinDataVars {
            minecraft_jar: &dirs_arc.minecraft_jar_path,
            minecraft_version: &dirs_arc.minecraft_version,
            shared_dir: &dirs_arc.shared_dir,
            installer_jar: &dirs_arc.installer_jar_path,
            libraries_dir: &dirs_arc.libraries_dir,
        };
        resolve_data_map(&profile_arc, &mut archive, &dirs_arc.work_dir, &builtins)
    })
    .await
    .map_err(|err| CoreError::join_io(&dirs.installer_jar_path, &err))?
}

struct SingleProcessorArgs<'a> {
    profile: &'a Arc<InstallProfile>,
    proc_idx: usize,
    data_map: &'a Arc<BTreeMap<String, String>>,
    dirs: &'a Arc<RunnerDirs>,
    ctx: &'a ProcessorRunContext<'a>,
    timeout: Duration,
    cancel: &'a CancellationToken,
}

async fn run_single_processor(args: SingleProcessorArgs<'_>) -> Result<()> {
    let SingleProcessorArgs {
        profile,
        proc_idx,
        data_map,
        dirs,
        ctx,
        timeout,
        cancel,
    } = args;
    let profile_arc = Arc::clone(profile);
    let data_arc = Arc::clone(data_map);
    let dirs_arc = Arc::clone(dirs);
    let cmd_args = tokio::task::spawn_blocking(move || {
        prepare_processor_args(
            &profile_arc.processors[proc_idx],
            &data_arc,
            &dirs_arc.libraries_dir,
        )
    })
    .await
    .map_err(|err| CoreError::join_io(&dirs.libraries_dir, &err))??;

    run_monitored_java_with_timeout(MonitoredJavaSpec {
        java_executable: ctx.java_executable,
        args: &cmd_args,
        working_dir: &dirs.shared_dir,
        label: &profile.processors[proc_idx].jar,
        sanitizer: ctx.sanitizer,
        cancel,
        timeout,
    })
    .await
}

fn prepare_processor_args(
    proc_spec: &ProcessorSpec,
    data_map: &BTreeMap<String, String>,
    libraries_dir: &Path,
) -> Result<Vec<String>> {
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
    Ok(cmd_args)
}

fn resolve_outputs(
    proc_spec: &ProcessorSpec,
    data_map: &BTreeMap<String, String>,
    libraries_dir: &Path,
    shared_dir: &Path,
    work_dir: &Path,
) -> Result<Vec<(PathBuf, String)>> {
    let allowed_roots = [libraries_dir, shared_dir, work_dir];
    let mut outputs = Vec::with_capacity(proc_spec.outputs.len());
    for (raw_path, raw_sha1) in &proc_spec.outputs {
        let path_str = expand_processor_token(raw_path, data_map, libraries_dir)?;
        let sha1 = expand_processor_token(raw_sha1, data_map, libraries_dir)?
            .trim()
            .to_ascii_lowercase();
        let validated = validate_output_path_within_roots(Path::new(&path_str), &allowed_roots)?;
        outputs.push((validated, sha1));
    }
    Ok(outputs)
}

async fn all_outputs_valid(outputs: &[(PathBuf, String)]) -> Result<bool> {
    for (path, sha1) in outputs {
        if !verify_file(path, None, Some(&ExpectedHash::sha1(sha1))).await? {
            return Ok(false);
        }
    }
    Ok(true)
}

async fn verify_outputs_after_run(outputs: Vec<(PathBuf, String)>) -> Result<()> {
    for (path, expected_sha1) in outputs {
        match tokio::fs::metadata(&path).await {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => {
                return Err(CoreError::InvalidMetadata {
                    detail: format!(
                        "processor expected output is not a file: {}",
                        path.display()
                    ),
                });
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {
                return Err(CoreError::InvalidMetadata {
                    detail: format!("processor expected output missing: {}", path.display()),
                });
            }
            Err(source) => return Err(CoreError::io(&path, source)),
        }
        let actual_sha1 = hash_file(&path, HashAlgorithm::Sha1).await?;
        if !actual_sha1.eq_ignore_ascii_case(&expected_sha1) {
            return Err(CoreError::HashMismatch {
                path,
                expected: expected_sha1,
                actual: actual_sha1,
            });
        }
    }
    Ok(())
}
