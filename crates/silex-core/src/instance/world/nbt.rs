//! 纯 Rust 轻量大端 NBT（含 GZip / 未压缩）安全解析器。
//!
//! 仅覆盖读取 `level.dat` 等存档元数据所需的核心能力，内置：
//! - 解压防炸弹上限（[`MAX_LEVEL_DAT_BYTES`] = 16 MiB）；
//! - 复合/列表递归深度上限（[`MAX_NBT_DEPTH`] = 64）；
//! - 分配前剩余字节校验与 `TAG_List(TAG_End, len > 0)` 零字节元素炸弹拦截；
//! - 标准 UTF-8 与 Java Modified UTF-8（`0xC0 0x80`、CESU-8 代理对）安全解码。

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;

use crate::error::{CoreError, Result};

/// `level.dat` 解压或原始字节最大允许大小（16 MiB）。
pub const MAX_LEVEL_DAT_BYTES: u64 = 16 * 1024 * 1024;

/// NBT 嵌套容器最大允许递归深度。
pub const MAX_NBT_DEPTH: usize = 64;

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

/// 从本地文件读取并解析 GZip 压缩或未压缩的根 `TAG_Compound`。
pub fn read_nbt_file(path: &Path) -> Result<NbtCompound> {
    let raw = fs::read(path).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })?;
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
    let _root_name = cursor.read_string()?;
    read_compound(&mut cursor, 0)
}

/// 轻量只读字节游标，全部切片读取均经过边界检查。
struct Cursor<'a> {
    rest: &'a [u8],
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { rest: bytes }
    }

    fn remaining(&self) -> usize {
        self.rest.len()
    }

    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8]> {
        if len > self.rest.len() {
            return Err(invalid_nbt(format!(
                "unexpected eof: need {len} bytes, remaining {}",
                self.rest.len()
            )));
        }
        let (head, tail) = self.rest.split_at(len);
        self.rest = tail;
        Ok(head)
    }

    fn read_u8(&mut self) -> Result<u8> {
        let slice = self.read_bytes(1)?;
        Ok(slice[0])
    }

    fn read_i8(&mut self) -> Result<i8> {
        Ok(self.read_u8()? as i8)
    }

    fn read_array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let bytes = self.read_bytes(N)?;
        bytes
            .try_into()
            .map_err(|_| invalid_nbt("failed to read fixed-width nbt scalar"))
    }

    fn read_i16(&mut self) -> Result<i16> {
        Ok(i16::from_be_bytes(self.read_array::<2>()?))
    }

    fn read_u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.read_array::<2>()?))
    }

    fn read_i32(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.read_array::<4>()?))
    }

    fn read_i64(&mut self) -> Result<i64> {
        Ok(i64::from_be_bytes(self.read_array::<8>()?))
    }

    fn read_f32(&mut self) -> Result<f32> {
        Ok(f32::from_be_bytes(self.read_array::<4>()?))
    }

    fn read_f64(&mut self) -> Result<f64> {
        Ok(f64::from_be_bytes(self.read_array::<8>()?))
    }

    fn read_len(&mut self, elem_size: usize, kind: &str) -> Result<usize> {
        let raw = self.read_i32()?;
        if raw < 0 {
            return Err(invalid_nbt(format!("negative {kind} length: {raw}")));
        }
        let count = raw as usize;
        let needed = count
            .checked_mul(elem_size)
            .ok_or_else(|| invalid_nbt(format!("{kind} length overflow: {count}")))?;
        if needed > self.remaining() {
            return Err(invalid_nbt(format!(
                "{kind} length {count} requires {needed} bytes, remaining {}",
                self.remaining()
            )));
        }
        Ok(count)
    }

    fn read_string(&mut self) -> Result<String> {
        let len = usize::from(self.read_u16()?);
        let raw = self.read_bytes(len)?;
        Ok(decode_modified_utf8(raw))
    }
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

/// 解码标准 UTF-8 或 Java Modified UTF-8（兼容 `0xC0 0x80` 空字符与 CESU-8 代理对）。
fn decode_modified_utf8(bytes: &[u8]) -> String {
    if let Ok(valid) = std::str::from_utf8(bytes) {
        return valid.to_owned();
    }

    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b0 = bytes[i];
        if b0 < 0x80 {
            out.push(b0 as char);
            i += 1;
        } else if (b0 & 0xE0) == 0xC0 && i + 1 < bytes.len() && (bytes[i + 1] & 0xC0) == 0x80 {
            let cp = u32::from(b0 & 0x1F) << 6 | u32::from(bytes[i + 1] & 0x3F);
            out.push(char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER));
            i += 2;
        } else if (b0 & 0xF0) == 0xE0
            && i + 2 < bytes.len()
            && (bytes[i + 1] & 0xC0) == 0x80
            && (bytes[i + 2] & 0xC0) == 0x80
        {
            let cp = (u32::from(b0 & 0x0F) << 12)
                | (u32::from(bytes[i + 1] & 0x3F) << 6)
                | u32::from(bytes[i + 2] & 0x3F);
            if (0xD800..=0xDBFF).contains(&cp)
                && i + 5 < bytes.len()
                && (bytes[i + 3] & 0xF0) == 0xE0
                && (bytes[i + 4] & 0xC0) == 0x80
                && (bytes[i + 5] & 0xC0) == 0x80
            {
                let low = (u32::from(bytes[i + 3] & 0x0F) << 12)
                    | (u32::from(bytes[i + 4] & 0x3F) << 6)
                    | u32::from(bytes[i + 5] & 0x3F);
                if (0xDC00..=0xDFFF).contains(&low) {
                    let combined = 0x10000 + ((cp - 0xD800) << 10) + (low - 0xDC00);
                    out.push(char::from_u32(combined).unwrap_or(char::REPLACEMENT_CHARACTER));
                    i += 6;
                    continue;
                }
            }
            out.push(char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER));
            i += 3;
        } else {
            out.push(char::REPLACEMENT_CHARACTER);
            i += 1;
        }
    }
    out
}

fn invalid_nbt(detail: impl Into<String>) -> CoreError {
    CoreError::InvalidMetadata {
        detail: detail.into(),
    }
}
