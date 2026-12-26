//! 跨平台本机物理内存探测与自适应游戏内存分配策略。
//!
//! 参考 PCL CE 的分段递减分配思想，并结合真实 Minecraft JVM 运行特征扩展：
//! - 支持实例负载画像（启用模组数量、光影包存在与否、目标 Java 位数）；
//! - 同时约束物理总内存比例与当前可用内存，预留 OS 与 JVM 堆外（Metaspace / DirectBuffer / LWJGL / 驱动）缓冲，
//!   避免触发 Windows 虚拟内存交换；
//! - 设置避免 G1GC 暂停退化的软上限（12 GiB），并对 32 位 Java 强制 1024 MiB 安全上限；
//! - `-Xmx` 与 `-Xms` 均按 256 MiB 步长对齐，`-Xms` 随 `-Xmx` 动态计算以减少大型包启动期反复扩容。

use std::path::Path;

use sysinfo::{MemoryRefreshKind, RefreshKind, System};

use crate::platform::java::JavaArch;

/// 堆大小对齐步长（MiB）。
pub const MEMORY_STEP_MB: u64 = 256;

/// 自动分配允许的最低堆大小（MiB）。
pub const MIN_AUTO_HEAP_MB: u64 = 512;

/// 32 位 Java 的最大安全堆上限（MiB）。
pub const JAVA_32BIT_MAX_HEAP_MB: u64 = 1024;

/// 避免 G1GC 暂停退化的自动分配软上限（12 GiB）。
pub const SOFT_GC_MAX_HEAP_MB: u64 = 12 * 1024;

/// 自动分配下 `-Xms` 的默认封顶值（4 GiB），避免启动即占用过多未用内存。
const AUTO_XMS_CAP_MB: u64 = 4096;

/// 实例负载画像，用于自动内存分配算法评估合理堆大小。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InstanceMemoryProfile {
    /// 启用的模组数量（`mods/` 目录下非 `.disabled` 的 `.jar` 数量）。
    pub mod_count: usize,
    /// 是否存在光影包（`shaderpacks/` 目录非空）。
    pub has_shaders: bool,
    /// 目标 Java 是否为 32 位运行时。
    pub is_32bit_java: bool,
}

impl InstanceMemoryProfile {
    /// 扫描实例目录（`mods/` 与 `shaderpacks/`）并结合目标 Java 架构构建轻量负载画像。
    ///
    /// 目录不存在或无权限读取时安全回退为 0 / `false`，不会中断启动流程。
    pub fn from_instance_dir(instance_dir: &Path, java_arch: Option<JavaArch>) -> Self {
        let mod_count = count_enabled_mods(&instance_dir.join("mods"));
        let has_shaders = has_shaderpacks(&instance_dir.join("shaderpacks"));
        let is_32bit_java = matches!(java_arch, Some(JavaArch::X86));
        Self {
            mod_count,
            has_shaders,
            is_32bit_java,
        }
    }
}

/// 自动内存分配计算结果与推荐依据（单位：MiB）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryRecommendation {
    /// 推荐的最大堆内存（`-Xmx`，MiB）。
    pub max_mb: u32,
    /// 推荐的初始堆内存（`-Xms`，MiB）。
    pub min_mb: u32,
    /// 预留给操作系统与 JVM 堆外内存的综合安全缓冲（MiB）。
    pub reserved_headroom_mb: u64,
    /// 按总内存与实例负载算出的理想目标堆大小（未受当前可用内存与 32 位上限裁剪，MiB）。
    pub ideal_target_mb: u32,
    /// 是否因 32 位 Java 触发安全上限裁剪。
    pub clamped_by_32bit: bool,
    /// 是否因当前可用物理内存偏紧而低于理想目标。
    pub constrained_by_available: bool,
}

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

    /// 根据可选实例画像计算推荐的 `-Xmx` / `-Xms` 及推荐依据。
    ///
    /// 当 `profile` 为 `None`（例如全局设置页无具体实例上下文）时，使用默认原版基准画像。
    pub fn recommend(&self, profile: Option<&InstanceMemoryProfile>) -> MemoryRecommendation {
        let default_profile = InstanceMemoryProfile::default();
        self.recommend_for(profile.unwrap_or(&default_profile))
    }

    /// 根据给定实例负载画像计算推荐的 `-Xmx` / `-Xms` 及推荐依据。
    pub fn recommend_for(&self, profile: &InstanceMemoryProfile) -> MemoryRecommendation {
        let os_headroom_mb = os_reserve_mb(self.total_mb);
        let (t1, t2, t3) = instance_tier_targets_mb(profile);

        // 1. 参考 PCL CE 分段递减策略：在扣除 OS 缓冲后的总内存预算上逐段分配至实例理想目标。
        let total_budget_mb = self.total_mb.saturating_sub(os_headroom_mb) as f64;
        let staged_mb = compute_staged_target_mb(total_budget_mb, t1, t2, t3);
        // 物理总内存比例硬帽（不超过总内存 75%，且不超过 GC 软上限）。
        let total_ratio_cap_mb = (self.total_mb.saturating_mul(3) / 4).min(SOFT_GC_MAX_HEAP_MB);
        let ideal_raw_mb = (staged_mb.round().max(0.0) as u64)
            .min(total_ratio_cap_mb)
            .min(SOFT_GC_MAX_HEAP_MB);

        // 2. 结合当前可用内存，扣除 OS 缓冲与 JVM 堆外开销（固定 256 MiB + 约 20% 堆外比例）。
        //    即：heap + 256 + 0.2 * heap <= available - os_headroom  =>  heap <= (avail - os - 256) * 5 / 6
        let process_avail_mb = self.available_mb.saturating_sub(os_headroom_mb);
        let safe_heap_by_avail_mb = process_avail_mb
            .saturating_sub(256)
            .saturating_mul(5)
            / 6;

        let constrained_by_available = safe_heap_by_avail_mb < ideal_raw_mb;
        let mut raw_max_mb = ideal_raw_mb.min(safe_heap_by_avail_mb);

        // 3. 32 位 Java 强制安全上限（1024 MiB）。
        let clamped_by_32bit = profile.is_32bit_java && raw_max_mb > JAVA_32BIT_MAX_HEAP_MB;
        if profile.is_32bit_java {
            raw_max_mb = raw_max_mb.min(JAVA_32BIT_MAX_HEAP_MB);
        }

        // 4. 按 256 MiB 步长向下取整，并保证不低于安全下限（物理极小内存机器除外）。
        let abs_max_mb = if profile.is_32bit_java {
            JAVA_32BIT_MAX_HEAP_MB.min(self.total_mb.saturating_sub(512).max(MIN_AUTO_HEAP_MB))
        } else {
            self.total_mb
                .saturating_sub(512)
                .clamp(MIN_AUTO_HEAP_MB, SOFT_GC_MAX_HEAP_MB)
        };
        let floor_mb = MIN_AUTO_HEAP_MB.min(abs_max_mb);
        let max_mb = align_down_step(raw_max_mb).clamp(floor_mb, abs_max_mb) as u32;

        // 5. `-Xms` 按 `-Xmx` 动态计算（约 50%，上限 4096 MiB，按 256 MiB 步长对齐）。
        let min_mb = compute_auto_min_mb(max_mb);

        let ideal_target_mb = align_down_step(ideal_raw_mb).clamp(floor_mb, abs_max_mb) as u32;
        // 综合缓冲 = OS 预留 + 估算的 JVM 堆外开销（256 MiB + 20% 堆）。
        let estimated_offheap_mb = 256_u64.saturating_add(u64::from(max_mb) / 5);
        let reserved_headroom_mb = os_headroom_mb.saturating_add(estimated_offheap_mb);

        MemoryRecommendation {
            max_mb,
            min_mb,
            reserved_headroom_mb,
            ideal_target_mb,
            clamped_by_32bit,
            constrained_by_available,
        }
    }

    /// 自动配置模式下推荐分配给游戏的最大内存（`-Xmx`，MiB，使用默认基准画像）。
    pub fn recommended_max_mb(&self) -> u32 {
        self.recommend(None).max_mb
    }

    /// 自动配置模式下推荐的初始内存（`-Xms`，MiB，使用默认基准画像）。
    pub fn recommended_min_mb(&self) -> u32 {
        self.recommend(None).min_mb
    }
}

/// 按物理总内存估算操作系统基础预留缓冲（MiB）。
fn os_reserve_mb(total_mb: u64) -> u64 {
    if total_mb < 6144 {
        768
    } else if total_mb < 16384 {
        1536
    } else {
        2048
    }
}

/// 按实例负载画像（原版 / 轻量 / 常规 / 大型整合包 + 光影加成）给出 3 段目标阈值（MiB）。
fn instance_tier_targets_mb(profile: &InstanceMemoryProfile) -> (f64, f64, f64) {
    let mods = profile.mod_count as f64;
    let (mut t1, mut t2, mut t3) = if profile.mod_count == 0 {
        // 原版：1.5G -> 2.5G -> 4.0G
        (1536.0, 2560.0, 4096.0)
    } else if profile.mod_count <= 30 {
        // 轻量模组（1~30）：最高约 5.5G~6.0G
        (
            2048.0 + mods * 16.0,
            3072.0 + mods * 32.0,
            4608.0 + mods * 48.0,
        )
    } else if profile.mod_count <= 120 {
        // 常规模组（31~120）：最高约 8.5G~9.0G
        let over = mods - 30.0;
        (
            2560.0 + over * 12.0,
            4096.0 + over * 24.0,
            6144.0 + over * 32.0,
        )
    } else {
        // 大型整合包（>120）：平滑增长至 12 GiB 软上限
        let over = (mods - 120.0).min(280.0);
        (
            3584.0 + over * 8.0,
            6144.0 + over * 14.0,
            8960.0 + over * 12.0,
        )
    };

    if profile.has_shaders {
        t1 += 512.0;
        t2 += 1024.0;
        t3 += 1024.0;
    }

    let cap = SOFT_GC_MAX_HEAP_MB as f64;
    (t1.min(cap), t2.min(cap), t3.min(cap))
}

/// 分段递减分配：依次按 100% / 70% / 40% 的边际比例把预算分配到 `(t1, t2, t3)`。
fn compute_staged_target_mb(budget_mb: f64, t1: f64, t2: f64, t3: f64) -> f64 {
    let stages = [
        (t1, 1.00_f64),
        ((t2 - t1).max(0.0), 0.70_f64),
        ((t3 - t2).max(0.0), 0.40_f64),
    ];
    let mut give = 0.0_f64;
    let mut remaining = budget_mb.max(0.0);
    for (delta, ratio) in stages {
        if remaining < 128.0 || delta <= 0.0 {
            break;
        }
        give += (remaining * ratio).min(delta);
        remaining -= delta / ratio;
    }
    give
}

/// 将内存值按 256 MiB 步长向下对齐。
const fn align_down_step(mb: u64) -> u64 {
    (mb / MEMORY_STEP_MB) * MEMORY_STEP_MB
}

/// 根据已确定的 `-Xmx` 动态计算 `-Xms`（按 256 MiB 步长对齐，上限 4096 MiB）。
fn compute_auto_min_mb(max_mb: u32) -> u32 {
    let max_u64 = u64::from(max_mb);
    let raw_min = (max_u64 / 2).min(AUTO_XMS_CAP_MB);
    let stepped = align_down_step(raw_min);
    stepped.clamp(MIN_AUTO_HEAP_MB.min(max_u64), max_u64) as u32
}

/// 统计实例 `mods/` 目录下启用的 `.jar` 模组数量（跳过 `.disabled` 与子目录）。
fn count_enabled_mods(mods_dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(mods_dir) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| {
            if !entry.path().is_file() {
                return false;
            }
            let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
            lower.ends_with(".jar") && !lower.ends_with(".disabled")
        })
        .count()
}

/// 检测实例 `shaderpacks/` 目录是否包含至少一个光影包（跳过系统隐藏杂项与纯 `.txt` 配置）。
fn has_shaderpacks(shaderpacks_dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(shaderpacks_dir) else {
        return false;
    };
    entries.filter_map(Result::ok).any(|entry| {
        let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        !(lower.is_empty()
            || lower == ".ds_store"
            || lower == "thumbs.db"
            || lower == "desktop.ini"
            || lower.ends_with(".txt")
            || lower.ends_with(".disabled"))
    })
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
    fn vanilla_profile_scales_reasonably_without_overallocating() {
        let mem_16g = SystemMemoryInfo {
            total_mb: 16384,
            available_mb: 10240,
        };
        let rec_16g = mem_16g.recommend(None);
        assert_eq!(rec_16g.max_mb, 4096);
        assert_eq!(rec_16g.min_mb, 2048);
        assert!(!rec_16g.clamped_by_32bit);
        assert!(!rec_16g.constrained_by_available);

        // 即使 32 GiB 机器，原版也不盲目给到 8+ GiB
        let mem_32g = SystemMemoryInfo {
            total_mb: 32768,
            available_mb: 24576,
        };
        let rec_32g = mem_32g.recommend(None);
        assert_eq!(rec_32g.max_mb, 4096);
        assert_eq!(rec_32g.min_mb, 2048);
    }

    #[test]
    fn mod_tiers_increase_monotonically_and_respect_soft_gc_cap() {
        let mem_32g = SystemMemoryInfo {
            total_mb: 32768,
            available_mb: 24576,
        };

        let vanilla = mem_32g.recommend_for(&InstanceMemoryProfile::default());
        let light = mem_32g.recommend_for(&InstanceMemoryProfile {
            mod_count: 20,
            has_shaders: false,
            is_32bit_java: false,
        });
        let medium = mem_32g.recommend_for(&InstanceMemoryProfile {
            mod_count: 80,
            has_shaders: false,
            is_32bit_java: false,
        });
        let heavy = mem_32g.recommend_for(&InstanceMemoryProfile {
            mod_count: 250,
            has_shaders: false,
            is_32bit_java: false,
        });
        let extreme = mem_32g.recommend_for(&InstanceMemoryProfile {
            mod_count: 600,
            has_shaders: true,
            is_32bit_java: false,
        });

        assert!(vanilla.max_mb < light.max_mb);
        assert!(light.max_mb < medium.max_mb);
        assert!(medium.max_mb < heavy.max_mb);
        assert!(heavy.max_mb <= SOFT_GC_MAX_HEAP_MB as u32);
        assert_eq!(extreme.max_mb, SOFT_GC_MAX_HEAP_MB as u32);
        // -Xms 应按 256 MiB 对齐且封顶在 4096 MiB
        assert_eq!(extreme.min_mb, 4096);
        for rec in [vanilla, light, medium, heavy, extreme] {
            assert_eq!(u64::from(rec.max_mb) % MEMORY_STEP_MB, 0);
            assert_eq!(u64::from(rec.min_mb) % MEMORY_STEP_MB, 0);
            assert!(rec.min_mb <= rec.max_mb);
        }
    }

    #[test]
    fn shader_pack_adds_memory_headroom() {
        let mem_32g = SystemMemoryInfo {
            total_mb: 32768,
            available_mb: 24576,
        };
        let without_shader = mem_32g.recommend_for(&InstanceMemoryProfile {
            mod_count: 0,
            has_shaders: false,
            is_32bit_java: false,
        });
        let with_shader = mem_32g.recommend_for(&InstanceMemoryProfile {
            mod_count: 0,
            has_shaders: true,
            is_32bit_java: false,
        });
        assert_eq!(with_shader.max_mb, without_shader.max_mb + 1024);
    }

    #[test]
    fn tight_available_memory_reserves_os_and_offheap_buffer() {
        let mem_tight = SystemMemoryInfo {
            total_mb: 16384,
            available_mb: 3584,
        };
        let rec = mem_tight.recommend_for(&InstanceMemoryProfile {
            mod_count: 100,
            has_shaders: true,
            is_32bit_java: false,
        });
        // available 3584 - os 2048 = 1536; (1536 - 256) * 5 / 6 = 1066 -> 1024 MiB
        assert_eq!(rec.max_mb, 1024);
        assert_eq!(rec.min_mb, 512);
        assert!(rec.constrained_by_available);
        assert!(rec.reserved_headroom_mb >= 2048 + 256);

        // 极端可用内存不足时仍保证安全底线 512 MiB
        let mem_critical = SystemMemoryInfo {
            total_mb: 8192,
            available_mb: 1024,
        };
        let rec_critical = mem_critical.recommend(None);
        assert_eq!(rec_critical.max_mb, 512);
        assert_eq!(rec_critical.min_mb, 512);
        assert!(rec_critical.constrained_by_available);
    }

    #[test]
    fn java_32bit_enforces_hard_cap() {
        let mem_32g = SystemMemoryInfo {
            total_mb: 32768,
            available_mb: 24576,
        };
        let rec = mem_32g.recommend_for(&InstanceMemoryProfile {
            mod_count: 180,
            has_shaders: true,
            is_32bit_java: true,
        });
        assert_eq!(rec.max_mb, JAVA_32BIT_MAX_HEAP_MB as u32);
        assert_eq!(rec.min_mb, 512);
        assert!(rec.clamped_by_32bit);
    }

    #[test]
    fn scans_instance_dir_for_mods_and_shaders() {
        let tmp = std::env::temp_dir().join(format!(
            "silex-mem-profile-test-{}",
            std::process::id()
        ));
        let mods_dir = tmp.join("mods");
        let shaders_dir = tmp.join("shaderpacks");
        let _ = std::fs::remove_dir_all(&tmp);
        assert!(std::fs::create_dir_all(&mods_dir).is_ok());
        assert!(std::fs::create_dir_all(&shaders_dir).is_ok());

        // 2 个启用 mod、1 个禁用 mod、1 个非 jar 文件、1 个子目录
        assert!(std::fs::write(mods_dir.join("sodium.jar"), b"").is_ok());
        assert!(std::fs::write(mods_dir.join("IRIS.JAR"), b"").is_ok());
        assert!(std::fs::write(mods_dir.join("old.jar.disabled"), b"").is_ok());
        assert!(std::fs::write(mods_dir.join("readme.txt"), b"").is_ok());
        assert!(std::fs::create_dir_all(mods_dir.join("nested.jar")).is_ok());

        // 仅存在 .txt 时不算光影包
        assert!(std::fs::write(shaders_dir.join("BSL.zip.txt"), b"").is_ok());
        let p_no_shader = InstanceMemoryProfile::from_instance_dir(&tmp, Some(JavaArch::X64));
        assert_eq!(p_no_shader.mod_count, 2);
        assert!(!p_no_shader.has_shaders);
        assert!(!p_no_shader.is_32bit_java);

        // 放入光影包压缩包并切换为 32 位 Java
        assert!(std::fs::write(shaders_dir.join("Complementary.zip"), b"").is_ok());
        let p_shader_32 = InstanceMemoryProfile::from_instance_dir(&tmp, Some(JavaArch::X86));
        assert_eq!(p_shader_32.mod_count, 2);
        assert!(p_shader_32.has_shaders);
        assert!(p_shader_32.is_32bit_java);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
