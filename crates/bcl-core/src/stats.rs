//! 全局运行统计 —— 给仪表盘提供实时数据。
//!
//! 只放原子计数器，不涉及 IO，任何线程都能安全读写。

use std::sync::atomic::{AtomicU64, Ordering};

/// 下载相关计数。
#[derive(Debug, Default)]
pub struct DownloadCounters {
    /// 累计下载字节数。
    bytes: AtomicU64,
    /// 累计完成文件数。
    files: AtomicU64,
    /// 当前活跃的下载任务数。
    active: AtomicU64,
}

impl DownloadCounters {
    pub fn add_bytes(&self, n: u64) {
        self.bytes.fetch_add(n, Ordering::Relaxed);
    }

    pub fn add_file(&self) {
        self.files.fetch_add(1, Ordering::Relaxed);
    }

    pub fn begin_task(&self) {
        self.active.fetch_add(1, Ordering::Relaxed);
    }

    pub fn end_task(&self) {
        self.active.fetch_sub(1, Ordering::Relaxed);
    }

    pub fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }

    pub fn files(&self) -> u64 {
        self.files.load(Ordering::Relaxed)
    }

    pub fn active(&self) -> u64 {
        self.active.load(Ordering::Relaxed)
    }
}

/// 进程级下载统计。
pub static DOWNLOAD: DownloadCounters = DownloadCounters {
    bytes: AtomicU64::new(0),
    files: AtomicU64::new(0),
    active: AtomicU64::new(0),
};

/// 采样器：按固定间隔把累计字节数转成瞬时速度。
#[derive(Debug, Clone)]
pub struct SpeedSampler {
    last_bytes: u64,
    last_ms: i64,
    speed: f64,
    history: Vec<f64>,
}

impl Default for SpeedSampler {
    fn default() -> Self {
        SpeedSampler {
            last_bytes: 0,
            last_ms: 0,
            speed: 0.0,
            history: Vec::with_capacity(48),
        }
    }
}

impl SpeedSampler {
    /// 每帧调用；间隔不足 200ms 时直接返回当前速度。
    pub fn sample(&mut self, bytes: u64, now_ms: i64) -> f64 {
        if self.last_ms == 0 {
            self.last_ms = now_ms;
            self.last_bytes = bytes;
            return 0.0;
        }
        let dt = now_ms - self.last_ms;
        if dt < 200 {
            return self.speed;
        }
        let delta = bytes.saturating_sub(self.last_bytes) as f64;
        self.speed = delta / (dt as f64 / 1000.0);
        self.last_bytes = bytes;
        self.last_ms = now_ms;

        self.history.push(self.speed);
        if self.history.len() > 48 {
            self.history.remove(0);
        }
        self.speed
    }

    pub fn speed(&self) -> f64 {
        self.speed
    }

    pub fn history(&self) -> &[f64] {
        &self.history
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_accumulate() {
        let c = DownloadCounters::default();
        c.add_bytes(100);
        c.add_bytes(50);
        assert_eq!(c.bytes(), 150);
        c.add_file();
        assert_eq!(c.files(), 1);
        c.begin_task();
        c.begin_task();
        c.end_task();
        assert_eq!(c.active(), 1);
    }

    #[test]
    fn sampler_computes_speed() {
        let mut s = SpeedSampler::default();
        assert_eq!(s.sample(0, 1000), 0.0);
        // 1000ms 内多了 2048 字节 → 约 2048 B/s
        let speed = s.sample(2048, 2000);
        assert!((speed - 2048.0).abs() < 1.0, "实际 {speed}");
        assert_eq!(s.history().len(), 1);
    }

    #[test]
    fn sampler_ignores_tiny_intervals() {
        let mut s = SpeedSampler::default();
        s.sample(0, 1000);
        // 间隔不足 200ms，保持上一次的速度
        assert_eq!(s.sample(9999, 1050), 0.0);
    }
}
