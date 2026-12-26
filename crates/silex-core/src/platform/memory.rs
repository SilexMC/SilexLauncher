//! 跨平台本机物理内存探测与自动分配策略。

use sysinfo::{MemoryRefreshKind, RefreshKind, System};

/// 本机物理内存快照（单位：MiB）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SystemMemoryInfo {
    /// 已安装的物理内存总量（MiB）。
    pub total_mb: u64,
    /// 当前可用物理内存（MiB）。
    pub available_mb: u64,
}

impl SystemMemoryInfo {
    /// 当前已使用物理内存（MiB）。
    pub fn used_mb(&self) -> u64 {
        self.total_mb.saturating_sub(self.available_mb)
    }

    /// 自动配置模式下推荐分配给游戏的最大内存（`-Xmx`，MiB）。
    ///
    /// 按总内存分档并结合当前可用内存预留系统缓冲，按 256 MiB 步长向下取整。
    pub fn recommended_max_mb(&self) -> u32 {
        let headroom_mb: u64 = if self.total_mb >= 8192 { 1024 } else { 512 };
        let safe_avail_mb = self.available_mb.saturating_sub(headroom_mb);

        let target_mb: u64 = if self.total_mb < 6144 {
            2048
        } else if self.total_mb < 24576 {
            4096
        } else {
            6144
        };

        let raw = target_mb.min(safe_avail_mb);
        let stepped = (raw / 256) * 256;
        let max_by_total = self.total_mb.saturating_sub(512).max(512);
        stepped.clamp(512.min(max_by_total), max_by_total) as u32
    }

    /// 自动配置模式下推荐的初始内存（`-Xms`，MiB）。
    pub fn recommended_min_mb(&self) -> u32 {
        512_u32.min(self.recommended_max_mb())
    }
}

/// 探测本机物理内存总量与当前可用内存（基于 `sysinfo`，跨平台且零 `unsafe`）。
pub fn probe_system_memory() -> Option<SystemMemoryInfo> {
    const MIB: u64 = 1024 * 1024;
    let sys = System::new_with_specifics(
        RefreshKind::new().with_memory(MemoryRefreshKind::everything()),
    );
    let total_mb = sys.total_memory() / MIB;
    if total_mb == 0 {
        return None;
    }
    let available_mb = sys.available_memory() / MIB;
    Some(SystemMemoryInfo {
        total_mb,
        available_mb,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probes_host_memory() {
        let info = probe_system_memory();
        assert!(info.is_some());
        if let Some(m) = info {
            assert!(m.total_mb > 0);
            assert!(m.available_mb <= m.total_mb);
            assert!(m.recommended_max_mb() >= 512);
        }
    }

    #[test]
    fn recommends_safe_auto_allocation() {
        let info_16g_ample = SystemMemoryInfo {
            total_mb: 16384,
            available_mb: 8192,
        };
        assert_eq!(info_16g_ample.recommended_max_mb(), 4096);
        assert_eq!(info_16g_ample.recommended_min_mb(), 512);

        let info_16g_tight = SystemMemoryInfo {
            total_mb: 16384,
            available_mb: 3500,
        };
        // 3500 - 1024 = 2476 -> 按 256 MiB 向下取整为 2304
        assert_eq!(info_16g_tight.recommended_max_mb(), 2304);
    }
}
