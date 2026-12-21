//! Hardware probe + quick memory-bandwidth benchmark used to recommend models.
//! Token generation on CPU is memory-bound: tk/s ≈ bandwidth / bytes-read-per-token.

use std::time::Instant;

#[derive(Clone, Debug, Default)]
pub struct HwInfo {
    pub cpu: String,
    pub cores: usize,
    pub threads: usize,
    pub simd: String,
    pub ram_total_gb: f64,
    pub ram_avail_gb: f64,
    pub gpus: Vec<String>,
    pub bandwidth_gbs: f64,
}

pub fn probe() -> HwInfo {
    use sysinfo::System;
    let Ok(mut sys) = System::new() else {
        return HwInfo {
            bandwidth_gbs: bandwidth(),
            ..Default::default()
        };
    };
    sys.refresh_memory();
    sys.refresh_cpu_all();
    let cpu = sys
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .unwrap_or_default();
    let threads = sys.cpus().len().max(1);
    let cores = System::physical_core_count().unwrap_or(threads);

    let mut simd = Vec::new();
    #[cfg(target_arch = "x86_64")]
    {
        if is_x86_feature_detected!("avx2") {
            simd.push("AVX2");
        }
        if is_x86_feature_detected!("avx512f") {
            simd.push("AVX-512");
        }
        if is_x86_feature_detected!("fma") {
            simd.push("FMA");
        }
    }

    HwInfo {
        cpu,
        cores,
        threads,
        simd: simd.join(" "),
        ram_total_gb: sys.total_memory() as f64 / 1e9,
        ram_avail_gb: sys.available_memory() as f64 / 1e9,
        gpus: gpus(),
        bandwidth_gbs: bandwidth(),
    }
}

/// Multi-threaded sequential read bandwidth in GB/s (best of 3 passes over 512 MB).
fn bandwidth() -> f64 {
    let n = 64 * 1024 * 1024; // u64s = 512 MB
    let buf: Vec<u64> = (0..n as u64).collect();
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let chunk = n / threads;
    let mut best = 0.0f64;
    for _ in 0..3 {
        let t = Instant::now();
        let sum: u64 = std::thread::scope(|s| {
            let hs: Vec<_> = buf
                .chunks(chunk)
                .map(|c| s.spawn(move || c.iter().fold(0u64, |a, &x| a.wrapping_add(x))))
                .collect();
            hs.into_iter()
                .map(|h| h.join().unwrap())
                .fold(0, u64::wrapping_add)
        });
        std::hint::black_box(sum);
        let gbs = (n * 8) as f64 / t.elapsed().as_secs_f64() / 1e9;
        best = best.max(gbs);
    }
    best
}

#[cfg(windows)]
fn gpus() -> Vec<String> {
    let mut cmd = std::process::Command::new("powershell");
    cmd.args([
        "-NoProfile",
        "-Command",
        "Get-CimInstance Win32_VideoController | ForEach-Object { $_.Name }",
    ]);
    crate::platform::no_window_flag(&mut cmd);
    cmd.output()
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(not(windows))]
fn gpus() -> Vec<String> {
    Vec::new()
}

impl HwInfo {
    /// A discrete GPU worth using with the Vulkan build.
    pub fn has_discrete_gpu(&self) -> bool {
        self.gpus.iter().any(|g| {
            let g = g.to_lowercase();
            g.contains("nvidia")
                || g.contains("radeon rx")
                || g.contains("arc a")
                || g.contains("arc b")
        })
    }

    /// Rough generation speed estimate for a model reading `active_gb` per token.
    pub fn estimate_tps(&self, active_gb: f64) -> f64 {
        if self.bandwidth_gbs <= 0.0 || active_gb <= 0.0 {
            return 0.0;
        }
        // llama.cpp typically reaches ~60 % of measured read bandwidth.
        0.6 * self.bandwidth_gbs / active_gb
    }

    pub fn fits(&self, size_gb: f64) -> bool {
        size_gb * 1.15 + 1.0 < self.ram_total_gb * 0.75
    }
}
