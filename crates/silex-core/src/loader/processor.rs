//! Mod Loader 受控 Java 后处理器（Processor）执行框架。

mod archive;
mod profile;
mod runner;

pub use archive::extract_embedded_maven_files;
pub(crate) use archive::{
    MAX_ARCHIVE_TEXT_BYTES, copy_zip_entry_to_file, extract_embedded_maven_paths,
    join_safe_relative_path, read_zip_entry_string,
};
pub use profile::{
    InstallProfile, ProcessorSpec, ProfileDataValue, expand_processor_token,
    parse_manifest_main_class, read_jar_main_class,
};
pub use runner::{
    DEFAULT_PROCESSOR_TIMEOUT, ProcessorEvent, ProcessorExecutionReport, ProcessorProgressCallback,
    ProcessorRunOptions, ProcessorRunner,
};
