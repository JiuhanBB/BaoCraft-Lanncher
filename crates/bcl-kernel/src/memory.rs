//! 自动内存分配 —— 对应 PCL 的 `PageSetupLaunch.GetRam`（`PageSetupLaunch.xaml.vb:273`）。
//!
//! PCL 的四阶段算法：按可用物理内存，分 100% / 70% / 40% / 15% 四个比例
//! 递进分配，目标值随 Mod 数量（每 150/90/50/25 个一档）或 OptiFine 变化，
//! 最后不低于最低保底。BCL 完整照搬这套数值，但内存探测换成跨平台实现：
//! * Linux：`/proc/meminfo` 的 `MemAvailable`
//! * macOS：`sysctl -n hw.memsize`（总内存，按 60% 估可用）
//! * Windows：`GlobalMemoryStatusEx`
//!
//! 手动档位也照 PCL 的非线性映射（0.3~1.5 / 2~8 / 9~16 / 18+ GB）。

use std::path::Path;

/// 可用物理内存（MB）。探测失败时返回 4096 MB 这个保守值。
pub fn available_mb() -> u64 {
    let mb = platform_available_mb().unwrap_or(4096);
    mb.clamp(512, 1024 * 1024)
}

#[cfg(target_os = "linux")]
fn platform_available_mb() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemAvailable:") {
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb / 1024);
        }
    }
    // 老内核没有 MemAvailable，退回 MemFree + Buffers + Cached
    let mut free = 0u64;
    let mut buffers = 0u64;
    let mut cached = 0u64;
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let key = it.next().unwrap_or("");
        let kb: u64 = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        match key {
            "MemFree:" => free = kb,
            "Buffers:" => buffers = kb,
            "Cached:" => cached = kb,
            _ => {}
        }
    }
    (free > 0).then_some((free + buffers + cached) / 1024)
}

#[cfg(target_os = "macos")]
fn platform_available_mb() -> Option<u64> {
    let out = std::process::Command::new("sysctl")
        .args(["-n", "hw.memsize"])
        .output()
        .ok()?;
    let bytes: u64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
    // 总内存的 60% 作为"可用"估值（macOS 的内存压缩机制下这比 MemFree 更合理）
    Some(bytes / 1024 / 1024 * 60 / 100)
}

#[cfg(target_os = "windows")]
fn platform_available_mb() -> Option<u64> {
    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }
    extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }
    let mut status: MemoryStatusEx = unsafe { std::mem::zeroed() };
    status.dw_length = std::mem::size_of::<MemoryStatusEx>() as u32;
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    (ok != 0).then_some(status.ull_avail_phys / 1024 / 1024)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn platform_available_mb() -> Option<u64> {
    None
}

/// 数一个实例的 mods 目录里有多少 Mod 文件。
pub fn count_mods(instance_dir: &Path) -> usize {
    let dir = instance_dir.join("mods");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| {
            e.path()
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| matches!(s.to_ascii_lowercase().as_str(), "jar" | "zip" | "litemod"))
                .unwrap_or(false)
        })
        .count()
}

/// 实例特征，决定四阶段目标值。
#[derive(Debug, Clone, Copy, Default)]
pub struct RamProfile {
    /// Mod 数量（可装 Mod 的版本才计入）。
    pub mod_count: usize,
    /// 是否为 OptiFine 版本。
    pub optifine: bool,
    /// 是否为可装 Mod 的版本。
    pub modable: bool,
}

impl RamProfile {
    /// 返回 (最低保底, 阶段1, 阶段2, 阶段3)，单位 GB。
    /// 数值与 PCL `GetRam` 完全一致。
    pub fn targets(self) -> (f64, f64, f64, f64) {
        if self.modable {
            let n = self.mod_count as f64;
            (
                0.5 + n / 150.0,
                1.5 + n / 90.0,
                2.7 + n / 50.0,
                4.5 + n / 25.0,
            )
        } else if self.optifine {
            (0.5, 1.5, 3.0, 5.0)
        } else {
            (0.5, 1.5, 2.5, 4.0)
        }
    }
}

/// PCL 四阶段自动分配算法，返回 MB。
pub fn auto_ram_mb(profile: RamProfile, available_mb: u64) -> u32 {
    let (min_gb, t1, t2, t3) = profile.targets();
    let mut available = available_mb as f64 / 1024.0;
    let mut give = 0.0f64;

    // 阶段一：0 ~ T1，吃 100%
    let d1 = t1;
    give += available.min(d1);
    available -= d1;
    if available >= 0.1 {
        // 阶段二：T1 ~ T2，吃 70%
        let d2 = t2 - t1;
        give += (available * 0.7).min(d2);
        available -= d2 / 0.7;
    }
    if available >= 0.1 {
        // 阶段三：T2 ~ T3，吃 40%
        let d3 = t3 - t2;
        give += (available * 0.4).min(d3);
        available -= d3 / 0.4;
    }
    if available >= 0.1 {
        // 阶段四：T3 ~ T3*2，吃 15%
        give += (available * 0.15).min(t3);
    }

    give = (give.max(min_gb) * 10.0).round() / 10.0;
    (give * 1024.0).round().clamp(512.0, 262_144.0) as u32
}

/// PCL `LaunchRamCustom` 的非线性手动档位 → MB。
pub fn manual_ram_mb(step: i64) -> u32 {
    let gb = if step <= 12 {
        step as f64 * 0.1 + 0.3
    } else if step <= 25 {
        (step - 12) as f64 * 0.5 + 1.5
    } else if step <= 33 {
        (step - 25) as f64 + 8.0
    } else {
        (step - 33) as f64 * 2.0 + 16.0
    };
    (gb * 1024.0).round().clamp(512.0, 262_144.0) as u32
}

/// 按实例目录直接算出推荐内存（便捷入口）。
pub fn recommend_mb(instance_dir: &Path, modable: bool, optifine: bool) -> u32 {
    auto_ram_mb(
        RamProfile {
            mod_count: count_mods(instance_dir),
            optifine,
            modable,
        },
        available_mb(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanilla_targets_match_pcl() {
        let (min, t1, t2, t3) = RamProfile::default().targets();
        assert_eq!((min, t1, t2, t3), (0.5, 1.5, 2.5, 4.0));
        let (min, t1, t2, t3) = RamProfile {
            optifine: true,
            ..Default::default()
        }
        .targets();
        assert_eq!((min, t1, t2, t3), (0.5, 1.5, 3.0, 5.0));
    }

    #[test]
    fn mod_count_scales_targets() {
        let p = RamProfile {
            modable: true,
            mod_count: 150,
            optifine: false,
        };
        let (min, t1, t2, t3) = p.targets();
        assert!((min - 1.5).abs() < 1e-9);
        assert!((t1 - (1.5 + 150.0 / 90.0)).abs() < 1e-9);
        assert!(t3 > t2 && t2 > t1);
    }

    #[test]
    fn auto_ram_never_below_minimum_and_grows_with_memory() {
        let p = RamProfile::default();
        let low = auto_ram_mb(p, 1024); // 1 GB
        let mid = auto_ram_mb(p, 8 * 1024);
        let high = auto_ram_mb(p, 64 * 1024);
        assert!(low >= 512);
        assert!(mid >= low);
        assert!(high > mid);
        assert!(high <= 262_144);
    }

    #[test]
    fn manual_steps_match_pcl_mapping() {
        assert_eq!(manual_ram_mb(0), 512); // 0.3 GB 被 512MB 下限兜住
        assert_eq!(manual_ram_mb(12), (1.5 * 1024.0) as u32);
        assert_eq!(manual_ram_mb(15), (3.0 * 1024.0) as u32);
        assert_eq!(manual_ram_mb(25), (8.0 * 1024.0) as u32);
        assert_eq!(manual_ram_mb(33), (16.0 * 1024.0) as u32);
        assert_eq!(manual_ram_mb(35), (20.0 * 1024.0) as u32);
    }

    #[test]
    fn available_memory_is_plausible() {
        let mb = available_mb();
        assert!((512..=1024 * 1024).contains(&mb));
    }

    #[test]
    fn count_mods_ignores_other_files() {
        let dir = std::env::temp_dir().join(format!("bcl-modcount-{}", std::process::id()));
        let mods = dir.join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("a.jar"), b"x").unwrap();
        std::fs::write(mods.join("b.jar.disabled"), b"x").unwrap();
        std::fs::write(mods.join("c.zip"), b"x").unwrap();
        std::fs::write(mods.join("readme.txt"), b"x").unwrap();
        assert_eq!(count_mods(&dir), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
