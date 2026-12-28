//! Minecraft 依赖库解析、Maven 坐标与原生库解压域。

pub mod libraries;
pub mod maven;
pub mod natives;

pub use libraries::{
    LibraryKind, MOJANG_LIBRARIES_BASE_URL, ResolvedLibrary, extract_library_download_tasks,
    resolve_libraries,
};
pub use maven::MavenCoordinate;
pub use natives::{
    MAX_NATIVE_ENTRY_BYTES, MAX_NATIVE_TOTAL_BYTES, NativesExtractOptions, NativesExtractReport,
    extract_native_reader, extract_native_reader_with_limits, extract_native_zip, natives_dir,
    prepare_natives, prepare_natives_to_dir,
};
