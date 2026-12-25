//! 纯 Rust 轻量大端 NBT（含 GZip / 未压缩）安全解析器。
//!
//! 仅覆盖读取 `level.dat` 等存档元数据所需的核心能力，内置：
//! - 解压防炸弹上限（[`MAX_LEVEL_DAT_BYTES`] = 16 MiB）；
//! - 复合/列表递归深度上限（[`MAX_NBT_DEPTH`] = 64）；
//! - 累计解码节点数量上限（[`MAX_NBT_NODES`] = 250_000），在列表分配前拦截内存放大；
//! - 分配前剩余字节校验与 `TAG_List(TAG_End, len > 0)` 零字节元素炸弹拦截；
//! - 标准 UTF-8 与 Java Modified UTF-8（`0xC0 0x80`、CESU-8 代理对）安全解码。

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;

use super::cursor::Cursor;
use crate::error::{CoreError, Result};

/// `level.dat` 解压或原始字节最大允许大小（16 MiB）。
pub const MAX_LEVEL_DAT_BYTES: u64 = 16 * 1024 * 1024;

/// NBT 嵌套容器最大允许递归深度。
pub const MAX_NBT_DEPTH: usize = 64;

/// 单次 NBT 解析允许的累计节点/元素总数上限（防御空复合列表内存放大）。
pub const MAX_NBT_NODES: usize = 250_000;

/// NBT 复合标签（键值对映射）。
pub type NbtCompound = BTreeMap<String, NbtTag>;

/// NBT 标签值（覆盖规范中全部 12 种有效载荷标签）。
#[derive(Debug, Clone, PartialEq)]
pub enum NbtTag {
    /// `TAG_Byte (1)`。
    Byte(i8),
    /// `TAG_Short (2)`。
    Short(i16),
    /// `TAG_Int (3)`。
    Int(i32),
    /// `TAG_Long (4)`。
    Long(i64),
    /// `TAG_Float (5)`。
    Float(f32),
    /// `TAG_Double (6)`。
    Double(f64),
    /// `TAG_Byte_Array (7)`。
    ByteArray(Vec<i8>),
    /// `TAG_String (8)`。
    String(String),
    /// `TAG_List (9)`。
    List(Vec<NbtTag>),
    /// `TAG_Compound (10)`。
    Compound(NbtCompound),
    /// `TAG_Int_Array (11)`。
    IntArray(Vec<i32>),
    /// `TAG_Long_Array (12)`。
    LongArray(Vec<i64>),
}

impl NbtTag {
    /// 以复合标签视图读取。
    pub fn as_compound(&self) -> Option<&NbtCompound> {
        match self {
            Self::Compound(map) => Some(map),
            _ => None,
        }
    }

    /// 以字符串视图读取。
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// 以 `i8` 字节值读取。
    pub fn as_i8(&self) -> Option<i8> {
        match self {
            Self::Byte(v) => Some(*v),
            _ => None,
        }
    }

    /// 以 `i32` 整数值读取。
    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Self::Int(v) => Some(*v),
            _ => None,
        }
    }

    /// 以 `i64` 长整数值读取。
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Long(v) => Some(*v),
            _ => None,
        }
    }

    /// 将 `TAG_Byte` 解释为布尔标记（非 0 为 `true`）。
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Byte(v) => Some(*v != 0),
            _ => None,
        }
    }
}

/// 从本地文件读取并解析 GZip 压缩或未压缩的根 `TAG_Compound`（带预检与流式上限防 OOM）。
pub fn read_nbt_file(path: &Path) -> Result<NbtCompound> {
    let file = File::open(path).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let meta = file.metadata().map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if meta.len() > MAX_LEVEL_DAT_BYTES {
        return Err(invalid_nbt(format!(
            "nbt file {} exceeds limit of {MAX_LEVEL_DAT_BYTES} bytes",
            path.display()
        )));
    }
    let mut raw = Vec::new();
    file.take(MAX_LEVEL_DAT_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    if raw.len() as u64 > MAX_LEVEL_DAT_BYTES {
        return Err(invalid_nbt(format!(
            "nbt file {} exceeds limit of {MAX_LEVEL_DAT_BYTES} bytes",
            path.display()
        )));
    }
    parse_nbt_gzip_or_raw(&raw)
}

/// 自动识别 GZip 魔数（`0x1f 0x8b`）并限量解压或直接解析原始 NBT 字节流。
pub fn parse_nbt_gzip_or_raw(bytes: &[u8]) -> Result<NbtCompound> {
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut decoder = GzDecoder::new(bytes).take(MAX_LEVEL_DAT_BYTES + 1);
        let mut decompressed = Vec::new();
        decoder
            .read_to_end(&mut decompressed)
            .map_err(|err| invalid_nbt(format!("failed to decompress gzip nbt: {err}")))?;
        if decompressed.len() as u64 > MAX_LEVEL_DAT_BYTES {
            return Err(invalid_nbt(format!(
                "decompressed nbt exceeds limit of {MAX_LEVEL_DAT_BYTES} bytes"
            )));
        }
        parse_nbt_bytes(&decompressed)
    } else {
        if bytes.len() as u64 > MAX_LEVEL_DAT_BYTES {
            return Err(invalid_nbt(format!(
                "raw nbt exceeds limit of {MAX_LEVEL_DAT_BYTES} bytes"
            )));
        }
        parse_nbt_bytes(bytes)
    }
}

/// 解析未压缩的大端 NBT 字节流，要求根节点为 `TAG_Compound (10)`。
pub fn parse_nbt_bytes(bytes: &[u8]) -> Result<NbtCompound> {
    let mut cursor = Cursor::new(bytes);
    let root_tag = cursor.read_u8()?;
    if root_tag != 10 {
        return Err(invalid_nbt(format!(
            "expected root TAG_Compound (10), got {root_tag}"
        )));
    }
    cursor.consume_node()?;
    let _root_name = cursor.read_string()?;
    read_compound(&mut cursor, 0)
}

fn read_compound(cursor: &mut Cursor<'_>, depth: usize) -> Result<NbtCompound> {
    if depth > MAX_NBT_DEPTH {
        return Err(invalid_nbt(format!(
            "nbt nesting depth exceeds limit of {MAX_NBT_DEPTH}"
        )));
    }
    let mut map = BTreeMap::new();
    loop {
        let tag_id = cursor.read_u8()?;
        if tag_id == 0 {
            break;
        }
        cursor.consume_node()?;
        let name = cursor.read_string()?;
        let value = read_payload(cursor, tag_id, depth + 1)?;
        map.insert(name, value);
    }
    Ok(map)
}

fn read_payload(cursor: &mut Cursor<'_>, tag_id: u8, depth: usize) -> Result<NbtTag> {
    match tag_id {
        1 => Ok(NbtTag::Byte(cursor.read_i8()?)),
        2 => Ok(NbtTag::Short(cursor.read_i16()?)),
        3 => Ok(NbtTag::Int(cursor.read_i32()?)),
        4 => Ok(NbtTag::Long(cursor.read_i64()?)),
        5 => Ok(NbtTag::Float(cursor.read_f32()?)),
        6 => Ok(NbtTag::Double(cursor.read_f64()?)),
        7 => {
            let count = cursor.read_len(1, "TAG_Byte_Array")?;
            let bytes = cursor.read_bytes(count)?;
            Ok(NbtTag::ByteArray(bytes.iter().map(|b| *b as i8).collect()))
        }
        8 => Ok(NbtTag::String(cursor.read_string()?)),
        9 => read_list(cursor, depth),
        10 => Ok(NbtTag::Compound(read_compound(cursor, depth)?)),
        11 => {
            let count = cursor.read_len(4, "TAG_Int_Array")?;
            let mut out = Vec::with_capacity(count);
            for _ in 0..count {
                out.push(cursor.read_i32()?);
            }
            Ok(NbtTag::IntArray(out))
        }
        12 => {
            let count = cursor.read_len(8, "TAG_Long_Array")?;
            let mut out = Vec::with_capacity(count);
            for _ in 0..count {
                out.push(cursor.read_i64()?);
            }
            Ok(NbtTag::LongArray(out))
        }
        other => Err(invalid_nbt(format!("unknown nbt tag id: {other}"))),
    }
}

fn read_list(cursor: &mut Cursor<'_>, depth: usize) -> Result<NbtTag> {
    if depth > MAX_NBT_DEPTH {
        return Err(invalid_nbt(format!(
            "nbt nesting depth exceeds limit of {MAX_NBT_DEPTH}"
        )));
    }
    let elem_tag = cursor.read_u8()?;
    let raw_len = cursor.read_i32()?;
    if raw_len < 0 {
        return Err(invalid_nbt(format!("negative TAG_List length: {raw_len}")));
    }
    let count = raw_len as usize;
    if count == 0 {
        return Ok(NbtTag::List(Vec::new()));
    }
    if elem_tag == 0 {
        return Err(invalid_nbt(format!(
            "invalid TAG_List with TAG_End element type and non-zero length {count}"
        )));
    }
    let min_elem_size = min_tag_payload_size(elem_tag)?;
    let min_bytes = count
        .checked_mul(min_elem_size)
        .ok_or_else(|| invalid_nbt(format!("TAG_List length overflow: {count}")))?;
    if min_bytes > cursor.remaining() {
        return Err(invalid_nbt(format!(
            "TAG_List length {count} requires at least {min_bytes} bytes, remaining {}",
            cursor.remaining()
        )));
    }
    // 在分配 Vec 容量之前预扣累计节点预算，防止空复合标签列表触发数百 MiB 内存放大。
    cursor.reserve_nodes(count)?;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        items.push(read_payload(cursor, elem_tag, depth + 1)?);
    }
    Ok(NbtTag::List(items))
}

fn min_tag_payload_size(tag_id: u8) -> Result<usize> {
    match tag_id {
        1 => Ok(1),
        2 | 8 => Ok(2),
        3 | 5 | 7 | 11 | 12 => Ok(4),
        4 | 6 => Ok(8),
        9 => Ok(5),
        10 => Ok(1),
        other => Err(invalid_nbt(format!("unknown list element tag id: {other}"))),
    }
}

pub(super) fn invalid_nbt(detail: impl Into<String>) -> CoreError {
    CoreError::InvalidMetadata {
        detail: detail.into(),
    }
}
