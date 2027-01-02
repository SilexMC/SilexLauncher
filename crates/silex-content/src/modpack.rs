//! `.mrpack` 整合包解析、导入与瘦身导出引擎。

mod archive;
mod download;
mod export;
mod import;
mod loader;
mod model;
mod pack_writer;

#[cfg(test)]
pub(crate) use archive::read_mrpack_index;
pub use export::export_mrpack;
#[cfg(test)]
pub(crate) use import::import_mrpack;
pub use import::{MrpackImportProgress, import_mrpack_with_progress};
pub use model::{
    ExportContentIncludes, ExportFormat, ExportIncludeOptions, ExportInstanceIncludes,
    MrpackExportOptions, MrpackExportReport, MrpackImportOptions, MrpackImportReport,
};
#[cfg(test)]
pub(crate) use model::{
    MRPACK_INDEX_FILE_NAME, MrpackEnvSupport, MrpackFile, MrpackFileEnv, MrpackHashes, MrpackIndex,
    SILEX_PACK_MANIFEST_FILE_NAME,
};
pub use pack_writer::{ExportContentProbe, probe_export_content};

#[cfg(test)]
#[path = "../tests/unit/modpack.rs"]
mod tests;
