//! `silex-content` 集成测试共享夹具与工具函数。

#![allow(dead_code)]

use std::fs::{self, File};
use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, ImageFormat, Rgba, RgbaImage};
use rusqlite::params;
use silex_content::cache::RemoteCache;
use silex_content::modrinth::{
    DependencyType, FileHashes, ModrinthClient, ModrinthClientConfig, ModrinthInstaller,
    ProjectVersion, VersionDependency, VersionFile, VersionType,
};
use silex_content::store::{ResourceManager, compute_hashes_from_bytes, set_readonly};
use silex_content::test_support::lock_write_conn;
use silex_core::net::{HttpClientOptions, build_http_client};
use uuid::Uuid;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

/// 自动清理（含 Windows 只读属性解除）的临时目录守卫。
pub(super) struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    pub(super) fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!("silex-content-{label}-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        clear_readonly_tree(&self.path);
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// 递归解除目录内所有文件的只读属性，确保 Windows 上硬链接/CAS 临时目录可完整删除。
pub(super) fn clear_readonly_tree(dir: &Path) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                clear_readonly_tree(&p);
            } else {
                let _ = set_readonly(&p, false);
            }
        }
    }
}

/// 构造内存 ZIP 归档字节数组。
pub(super) fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default();
        for (name, content) in entries {
            writer.start_file(*name, opts).expect("start zip entry");
            writer.write_all(content).expect("write zip entry");
        }
        writer.finish().expect("finish zip");
    }
    cursor.into_inner()
}

/// 将指定条目直接写入磁盘 ZIP 文件（供 `.mrpack` 测试复用）。
pub(super) fn write_zip_file(dest: &Path, entries: &[(&str, &[u8])]) {
    let file = File::create(dest).expect("create zip file");
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default();
    for (name, data) in entries {
        zip.start_file(*name, opts).expect("start zip entry");
        zip.write_all(data).expect("write zip entry");
    }
    zip.finish().expect("finish zip");
}

/// 构造确定性不可压缩高熵 UTF-8 字符串，用于触发真实物理页增长或超限准入测试。
pub(super) fn make_incompressible_utf8(min_bytes: usize, seed: u64) -> String {
    let mut state = seed;
    let mut next_u32 = || -> u32 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 32) as u32
    };
    let mut out = String::with_capacity(min_bytes + 4);
    while out.len() < min_bytes {
        let bucket = next_u32() % 10;
        let code = match bucket {
            0..=5 => 0x0001 + (next_u32() % 0x007F),
            6..=7 => 0x0080 + (next_u32() % (0x07FF - 0x0080)),
            8 => 0x0800 + (next_u32() % (0xD7FF - 0x0800)),
            _ => 0x1_0000 + (next_u32() % (0x10_FFFF - 0x1_0000)),
        };
        if let Some(ch) = char::from_u32(code) {
            out.push(ch);
        }
    }
    out
}

/// 生成不透明测试 PNG 字节。
pub(super) fn make_png_bytes(width: u32, height: u32) -> Vec<u8> {
    let mut img = RgbaImage::new(width, height);
    for (x, y, pixel) in img.enumerate_pixels_mut() {
        *pixel = Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255]);
    }
    let mut buf = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
        .expect("encode png");
    buf
}

/// 生成带透明边框的动画 GIF 测试夹具。
pub(super) fn make_animated_gif_bytes(
    width: u32,
    height: u32,
    frame_count: usize,
    delay_ms: u32,
) -> Vec<u8> {
    let mut frames = Vec::with_capacity(frame_count);
    for idx in 0..frame_count {
        let mut img = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 0]));
        let r = ((idx * 37) % 256) as u8;
        let g = ((idx * 73) % 256) as u8;
        let b = ((idx * 113) % 256) as u8;
        for y in (height / 4)..((height * 3) / 4) {
            for x in (width / 4)..((width * 3) / 4) {
                img.put_pixel(x, y, Rgba([r, g, b, 255]));
            }
        }
        frames.push(Frame::from_parts(
            img,
            0,
            0,
            Delay::from_numer_denom_ms(delay_ms, 1),
        ));
    }
    let mut out = Vec::new();
    {
        let mut encoder = GifEncoder::new_with_speed(&mut out, 10);
        encoder.set_repeat(Repeat::Infinite).expect("set repeat");
        encoder.encode_frames(frames).expect("encode gif frames");
    }
    out
}

/// 直接修改测试用 `metadata_cache` 行的时间戳（跳过运行期时钟等待）。
pub(super) fn set_metadata_timestamps(
    cache: &RemoteCache,
    key: &str,
    fetched_at: i64,
    last_accessed_at: i64,
) {
    let conn = lock_write_conn(cache).expect("lock write conn");
    conn.execute(
        "UPDATE metadata_cache SET fetched_at = ?2, last_accessed_at = ?3 WHERE cache_key = ?1",
        params![key, fetched_at, last_accessed_at],
    )
    .expect("update metadata timestamps");
}

/// 直接修改测试用 `image_cache` 行的时间戳（跳过运行期时钟等待）。
pub(super) fn set_image_timestamps(
    cache: &RemoteCache,
    url_hash: &str,
    fetched_at: i64,
    last_accessed_at: i64,
) {
    let conn = lock_write_conn(cache).expect("lock write conn");
    conn.execute(
        "UPDATE image_cache SET fetched_at = ?2, last_accessed_at = ?3 WHERE url_hash = ?1",
        params![url_hash, fetched_at, last_accessed_at],
    )
    .expect("update image timestamps");
}

/// 构造指向本地 `wiremock` 服务的 `ModrinthClient` 与 `ResourceManager` 测试组合。
pub(super) fn make_modrinth_installer(
    base_url: &str,
    root: &Path,
) -> (ModrinthInstaller, ResourceManager) {
    let http = build_http_client(&HttpClientOptions::default()).expect("build http client");
    let client = ModrinthClient::with_config(
        http,
        ModrinthClientConfig {
            base_url: base_url.to_owned(),
            max_retries: 1,
            initial_backoff: Duration::from_millis(5),
            max_backoff: Duration::from_millis(20),
            max_response_bytes: 1024 * 1024,
            ..ModrinthClientConfig::default()
        },
    );
    let mgr = ResourceManager::from_root(root).expect("open resource manager");
    (ModrinthInstaller::new(client, mgr.clone()), mgr)
}

/// 构造测试用 Modrinth `ProjectVersion`。
pub(super) fn make_project_version(
    id: &str,
    project_id: &str,
    filename: &str,
    url: String,
    bytes: &[u8],
    deps: Vec<VersionDependency>,
    game_version: &str,
) -> ProjectVersion {
    let h = compute_hashes_from_bytes(bytes);
    ProjectVersion {
        id: id.to_owned(),
        project_id: project_id.to_owned(),
        name: format!("{project_id} {id}"),
        version_number: id.to_owned(),
        changelog: None,
        dependencies: deps,
        game_versions: vec![game_version.to_owned()],
        version_type: VersionType::Release,
        loaders: vec!["fabric".to_owned()],
        featured: true,
        date_published: None,
        downloads: 1,
        files: vec![VersionFile {
            hashes: FileHashes {
                sha512: h.sha512,
                sha1: h.sha1,
            },
            url,
            filename: filename.to_owned(),
            primary: true,
            size: h.size,
            file_type: None,
        }],
    }
}

/// 构造必需前置依赖描述。
pub(super) fn required_dep(project_id: &str, version_id: Option<&str>) -> VersionDependency {
    VersionDependency {
        version_id: version_id.map(str::to_owned),
        project_id: Some(project_id.to_owned()),
        file_name: None,
        dependency_type: DependencyType::Required,
    }
}
