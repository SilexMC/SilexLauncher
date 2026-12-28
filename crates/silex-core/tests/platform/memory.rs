use super::*;
use crate::platform::java::JavaArch;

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
    let tmp = std::env::temp_dir().join(format!("silex-mem-profile-test-{}", std::process::id()));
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
