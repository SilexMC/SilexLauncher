//! OptiFine 独立安装 `optifine.Patcher` 受控子进程执行器（复用 `loader::exec`）。

use std::path::Path;

use tokio_util::sync::CancellationToken;

use crate::error::{CoreError, Result};
use crate::game::launch::sanitizer::LogSanitizer;
use crate::game::loader::exec::run_monitored_java;
use crate::game::loader::io_err;

/// 调用 Java 执行 `optifine.Patcher`，生成独立运行所需的 OptiFine 库 JAR。
pub(super) async fn run_optifine_patcher(
    java_executable: &Path,
    shared_dir: &Path,
    installer_jar: &Path,
    minecraft_jar: &Path,
    output_jar: &Path,
    sanitizer: &LogSanitizer,
    cancel: &CancellationToken,
) -> Result<()> {
    if let Some(parent) = output_jar.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|source| io_err(parent, source))?;
    }

    let args = vec![
        "-cp".to_owned(),
        installer_jar.to_string_lossy().into_owned(),
        "optifine.Patcher".to_owned(),
        minecraft_jar.to_string_lossy().into_owned(),
        installer_jar.to_string_lossy().into_owned(),
        output_jar.to_string_lossy().into_owned(),
    ];

    run_monitored_java(
        java_executable,
        &args,
        shared_dir,
        "optifine.Patcher",
        sanitizer,
        cancel,
    )
    .await?;

    let meta = tokio::fs::metadata(output_jar)
        .await
        .map_err(|source| io_err(output_jar, source))?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(CoreError::InvalidMetadata {
            detail: format!(
                "optifine patcher produced empty or missing output jar: {}",
                output_jar.display()
            ),
        });
    }

    Ok(())
}
