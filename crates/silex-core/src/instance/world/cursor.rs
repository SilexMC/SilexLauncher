//! NBT 只读大端字节游标与累计节点预算控制。

use super::nbt::{MAX_NBT_NODES, invalid_nbt};
use super::utf8::decode_modified_utf8;
use crate::error::Result;

/// 轻量只读字节游标，全部切片读取均经过边界检查并追踪累计解码节点数。
pub(super) struct Cursor<'a> {
    rest: &'a [u8],
    nodes_seen: usize,
}

impl<'a> Cursor<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Self {
        Self {
            rest: bytes,
            nodes_seen: 0,
        }
    }

    pub(super) fn remaining(&self) -> usize {
        self.rest.len()
    }

    /// 预留 `count` 个 NBT 节点/元素预算，防止在 `Vec::with_capacity` 前触发内存放大。
    pub(super) fn reserve_nodes(&mut self, count: usize) -> Result<()> {
        let next = self
            .nodes_seen
            .checked_add(count)
            .ok_or_else(|| invalid_nbt(format!("nbt node count overflow: {count}")))?;
        if next > MAX_NBT_NODES {
            return Err(invalid_nbt(format!(
                "nbt node count exceeds limit of {MAX_NBT_NODES}"
            )));
        }
        self.nodes_seen = next;
        Ok(())
    }

    /// 消耗单个 NBT 节点预算（用于根节点与复合标签条目）。
    pub(super) fn consume_node(&mut self) -> Result<()> {
        self.reserve_nodes(1)
    }

    pub(super) fn read_bytes(&mut self, len: usize) -> Result<&'a [u8]> {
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

    pub(super) fn read_u8(&mut self) -> Result<u8> {
        let slice = self.read_bytes(1)?;
        Ok(slice[0])
    }

    pub(super) fn read_i8(&mut self) -> Result<i8> {
        Ok(self.read_u8()? as i8)
    }

    fn read_array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let bytes = self.read_bytes(N)?;
        bytes
            .try_into()
            .map_err(|_| invalid_nbt("failed to read fixed-width nbt scalar"))
    }

    pub(super) fn read_i16(&mut self) -> Result<i16> {
        Ok(i16::from_be_bytes(self.read_array::<2>()?))
    }

    pub(super) fn read_u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.read_array::<2>()?))
    }

    pub(super) fn read_i32(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.read_array::<4>()?))
    }

    pub(super) fn read_i64(&mut self) -> Result<i64> {
        Ok(i64::from_be_bytes(self.read_array::<8>()?))
    }

    pub(super) fn read_f32(&mut self) -> Result<f32> {
        Ok(f32::from_be_bytes(self.read_array::<4>()?))
    }

    pub(super) fn read_f64(&mut self) -> Result<f64> {
        Ok(f64::from_be_bytes(self.read_array::<8>()?))
    }

    pub(super) fn read_len(&mut self, elem_size: usize, kind: &str) -> Result<usize> {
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

    pub(super) fn read_string(&mut self) -> Result<String> {
        let len = usize::from(self.read_u16()?);
        let raw = self.read_bytes(len)?;
        Ok(decode_modified_utf8(raw))
    }
}
