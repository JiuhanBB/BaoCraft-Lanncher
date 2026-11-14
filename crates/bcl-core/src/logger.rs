//! 日志 —— 对应 PCL 的 `PclLogger`（`Modules/Base/PclLogger.vb`）。
//!
//! PCL 会把日志写到 `PCL/Logs/` 并按天切分。这里做同样的事：
//! * 同时输出到 stderr 与 `<appdata>/logs/bcl-YYYY-MM-DD.log`；
//! * 只保留最近 7 天；
//! * 支持 `RUST_LOG` 风格的环境变量覆盖级别。

use log::{Level, LevelFilter, Log, Metadata, Record};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 文件日志器。
pub struct FileLogger {
    dir: PathBuf,
    /// 当前写入的日期（用于切分）。
    current_day: Mutex<String>,
    level: LevelFilter,
}

impl FileLogger {
    /// 在 `dir` 下初始化日志，返回可安装的 logger。
    pub fn new(dir: impl Into<PathBuf>, level: LevelFilter) -> FileLogger {
        let dir = dir.into();
        let _ = std::fs::create_dir_all(&dir);
        FileLogger {
            dir,
            current_day: Mutex::new(today()),
            level,
        }
    }

    /// 清理超过 `keep_days` 天的日志。
    pub fn cleanup(&self, keep_days: u64) {
        let cutoff = std::time::SystemTime::now()
            .checked_sub(std::time::Duration::from_secs(keep_days * 86400));
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("log") {
                continue;
            }
            let too_old = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .zip(cutoff)
                .map(|(modified, cutoff)| modified < cutoff)
                .unwrap_or(false);
            if too_old {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    fn log_path(&self) -> PathBuf {
        self.dir.join(format!("bcl-{}.log", today()))
    }
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= self.level
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }

        let level = match record.level() {
            Level::Error => "ERROR",
            Level::Warn => "WARN ",
            Level::Info => "INFO ",
            Level::Debug => "DEBUG",
            Level::Trace => "TRACE",
        };
        let timestamp = chrono::Local::now().format("%H:%M:%S%.3f");
        let target = record.target();
        let line = format!("[{timestamp}] [{level}] {target}: {}\n", record.args());

        // stderr：GUI 子系统下没有控制台时句柄无效，`eprint!` 会 panic 并让进程直接退出，
        // 所以这里忽略写入错误。
        let _ = std::io::stderr().write_all(line.as_bytes());

        // 文件
        let day = today();
        let mut current = self.current_day.lock().unwrap();
        if *current != day {
            *current = day;
        }
        let path = self.log_path();
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
            let _ = file.write_all(line.as_bytes());
        }
    }

    fn flush(&self) {}
}

/// 初始化全局日志（stderr + 文件）。
pub fn init(log_dir: &Path) {
    let level = std::env::var("RUST_LOG")
        .ok()
        .and_then(|s| s.parse::<LevelFilter>().ok())
        .unwrap_or(LevelFilter::Info);

    let logger = FileLogger::new(log_dir, level);
    logger.cleanup(7);

    // 已经装过就忽略（例如测试里重复调用）
    if log::set_boxed_logger(Box::new(logger)).is_ok() {
        log::set_max_level(level);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_cleans_logs() {
        let dir = std::env::temp_dir().join("bcl-logger-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let logger = FileLogger::new(&dir, LevelFilter::Info);
        logger.log(
            &Record::builder()
                .args(format_args!("测试日志"))
                .level(Level::Info)
                .target("test")
                .build(),
        );
        logger.flush();

        let files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        assert_eq!(files.len(), 1, "应生成一个日志文件");

        let content = std::fs::read_to_string(&files[0]).unwrap();
        assert!(content.contains("测试日志"));
        assert!(content.contains("[INFO ]"));

        // 清理不会删掉当天的
        logger.cleanup(7);
        assert!(files[0].exists());
    }
}
