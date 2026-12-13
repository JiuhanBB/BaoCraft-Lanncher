//! 杂项工具：文件、哈希、时间、格式化、模糊搜索、打开外部程序。
//!
//! 对应 PCL 的 `ModBase.vb` 里散落的那堆静态方法，以及 MeloongCore 的
//! `FileUtils` / `StringUtils` / `GeneralUtils`。

use anyhow::{Context, Result};
use sha1::{Digest, Sha1};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// ---------------------------------------------------------------------------
// 文件
// ---------------------------------------------------------------------------

/// 递归创建目录（已存在不算错）。
pub fn create_dir_all(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path).with_context(|| format!("创建目录失败：{}", path.display()))
}

/// 原子写入：先写 `.tmp` 再改名，避免写一半崩溃把原文件弄坏。
pub fn write_atomic(path: &Path, data: impl AsRef<[u8]>) -> Result<()> {
    if let Some(parent) = path.parent() {
        create_dir_all(parent)?;
    }
    // 临时文件名带 pid + 递增序号：两个线程同时写同一个文件时不会互相踩
    // （固定名会出现"一个线程刚 rename，另一个线程还在写同一个 tmp"）。
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!(
        "{}.{}.{}.bcltmp",
        path.extension().and_then(|e| e.to_str()).unwrap_or(""),
        std::process::id(),
        n
    ));
    std::fs::write(&tmp, data.as_ref())
        .with_context(|| format!("写入临时文件失败：{}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("重命名失败：{}", path.display()))?;
    Ok(())
}

/// 读取文本，不存在时返回 `None`。
pub fn read_text(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// 列出目录下的文件（忽略错误）。
pub fn list_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_file() {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// 列出目录下的子目录（忽略错误）。
pub fn list_dirs(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// 递归复制目录。
pub fn copy_dir_all(from: &Path, to: &Path) -> Result<()> {
    create_dir_all(to)?;
    for entry in
        std::fs::read_dir(from).with_context(|| format!("读取目录失败：{}", from.display()))?
    {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_all(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)
                .with_context(|| format!("复制文件失败：{}", entry.path().display()))?;
        }
    }
    Ok(())
}

/// 删除文件或目录（忽略错误）。
pub fn remove_all(path: &Path) {
    if path.is_dir() {
        let _ = std::fs::remove_dir_all(path);
    } else if path.exists() {
        let _ = std::fs::remove_file(path);
    }
}

/// 目录占用大小（字节）。
pub fn dir_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                total += dir_size(&p);
            } else if let Ok(meta) = e.metadata() {
                total += meta.len();
            }
        }
    }
    total
}

// ---------------------------------------------------------------------------
// 哈希
// ---------------------------------------------------------------------------

/// 计算文件 SHA1（小写十六进制）。
pub fn sha1_file(path: &Path) -> Result<String> {
    let file =
        std::fs::File::open(path).with_context(|| format!("打开文件失败：{}", path.display()))?;
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut hasher = Sha1::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// 计算字节串 SHA1。
pub fn sha1_bytes(data: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

/// 计算字节串 MD5。
pub fn md5_bytes(data: &[u8]) -> String {
    format!("{:x}", md5::compute(data))
}

/// 校验文件 SHA1；`expect` 为空时视为通过。
pub fn verify_sha1(path: &Path, expect: &str) -> bool {
    if expect.is_empty() {
        return path.exists();
    }
    match sha1_file(path) {
        Ok(actual) => actual.eq_ignore_ascii_case(expect),
        Err(_) => false,
    }
}

// ---------------------------------------------------------------------------
// 时间
// ---------------------------------------------------------------------------

/// 当前 Unix 毫秒时间戳。
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 格式化时长，例如 `1:23` / `1:02:03`。
pub fn format_duration(d: Duration) -> String {
    let secs = d.as_secs();
    let (h, m, s) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

// ---------------------------------------------------------------------------
// 格式化
// ---------------------------------------------------------------------------

/// 人类可读的字节数。
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// 人类可读的速度。
pub fn format_speed(bytes_per_sec: f64) -> String {
    if bytes_per_sec <= 0.0 {
        "0 B/s".to_string()
    } else {
        format!("{}/s", format_bytes(bytes_per_sec as u64))
    }
}

/// 截断过长的文本。
pub fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let s: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{s}…")
    }
}

// ---------------------------------------------------------------------------
// 模糊搜索（对应 PCL 的 SearchSimilarity）
// ---------------------------------------------------------------------------

/// 计算查询串与目标串的相似度（0.0 ~ 1.0）。
///
/// 规则与 PCL 一致：
/// * 完全相等 → 1.0
/// * 前缀匹配 → 0.9 起步
/// * 子串匹配 → 0.8 起步
/// * 子序列匹配 → 按命中比例给分
pub fn similarity(target: &str, query: &str) -> f64 {
    if query.is_empty() {
        return 1.0;
    }
    let t = target.to_lowercase();
    let q = query.to_lowercase();

    if t == q {
        return 1.0;
    }
    if t.starts_with(&q) {
        return 0.9 + 0.1 * (q.chars().count() as f64 / t.chars().count().max(1) as f64);
    }
    if t.contains(&q) {
        return 0.75 + 0.1 * (q.chars().count() as f64 / t.chars().count().max(1) as f64);
    }

    // 子序列匹配
    let t_chars: Vec<char> = t.chars().collect();
    let mut idx = 0usize;
    let mut hit = 0usize;
    for qc in q.chars() {
        while idx < t_chars.len() {
            if t_chars[idx] == qc {
                hit += 1;
                idx += 1;
                break;
            }
            idx += 1;
        }
    }
    if hit == 0 {
        return 0.0;
    }
    let coverage = hit as f64 / q.chars().count() as f64;
    // 命中越分散分越低
    0.5 * coverage * (q.chars().count() as f64 / t.chars().count().max(1) as f64).sqrt()
}

/// 按相似度过滤并排序。
pub fn fuzzy_filter<'a, T, F>(items: &'a [T], query: &str, key: F, min: f64) -> Vec<&'a T>
where
    F: Fn(&T) -> &str,
{
    if query.trim().is_empty() {
        return items.iter().collect();
    }
    let mut scored: Vec<(f64, &T)> = items
        .iter()
        .map(|item| (similarity(key(item), query), item))
        .filter(|(s, _)| *s >= min)
        .collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().map(|(_, i)| i).collect()
}

// ---------------------------------------------------------------------------
// 外部程序
// ---------------------------------------------------------------------------

/// 取两个标记之间的子串（PCL `StringUtils.Between`），找不到返回 None。
pub fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = text.find(open)? + open.len();
    let rest = &text[start..];
    let end = rest.find(close)?;
    Some(&rest[..end])
}

/// 把浏览器拖入的 `file:///` 文本转成本地路径（PCL `DragHelper` 的等价物）。
pub fn file_url_to_path(text: &str) -> Option<std::path::PathBuf> {
    let t = text.trim().trim_matches('"');
    let rest = t.strip_prefix("file:///")?;
    // 百分号解码。必须**先解码再补根**：Windows 的 `file:///C:/x` 解码后
    // 自带盘符，若提前补成 `/C:/x`，会被当成"当前盘根下的 C: 目录"，
    // `is_file()` 恒为 false（从浏览器拖文件进启动器就静默失败）。
    let mut bytes = Vec::with_capacity(rest.len());
    let raw = rest.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' && i + 2 < raw.len() {
            if let (Some(hi), Some(lo)) = (hex_digit(raw[i + 1]), hex_digit(raw[i + 2])) {
                bytes.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        bytes.push(raw[i]);
        i += 1;
    }
    let decoded = String::from_utf8_lossy(&bytes);
    let d = decoded.as_bytes();
    // POSIX 的 `file:///tmp/x` 的根在 URL 里已经吃掉了，要补回前导 `/`。
    let has_drive = d.len() >= 2 && d[0].is_ascii_alphabetic() && d[1] == b':';
    let path = if has_drive {
        decoded.into_owned()
    } else {
        format!("/{decoded}")
    };
    let p = std::path::PathBuf::from(path);
    p.is_file().then_some(p)
}

/// 十六进制数字转值（只认 ASCII，非 ASCII 不当成转义）。
fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// 系统诊断信息（PCL `FeedbackInfo` 的等价物），用于反馈时写进日志。
pub fn system_diagnostics() -> Vec<String> {
    let mut out = vec![
        format!("BCL 版本：{}", crate::VERSION),
        format!(
            "操作系统：{} {} {}",
            std::env::consts::OS,
            std::env::consts::ARCH,
            std::env::consts::FAMILY
        ),
        format!("Minecraft 平台名：{}", crate::paths::os_name()),
        format!("游戏目录：{}", crate::paths::PATHS.game.display()),
        format!("配置目录：{}", crate::paths::PATHS.appdata.display()),
        format!("程序目录：{}", crate::paths::PATHS.base.display()),
        format!("可用内存：{} MB", crate::memory::available_mb()),
        format!(
            "Rust 版本：{}",
            option_env!("CARGO_PKG_RUST_VERSION").unwrap_or("unknown")
        ),
    ];
    out.push(format!(
        "游戏目录可写：{}",
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(crate::paths::PATHS.game.join(".bcl-write-test"))
            .map(|_| {
                let _ = std::fs::remove_file(crate::paths::PATHS.game.join(".bcl-write-test"));
                "是"
            })
            .unwrap_or("否")
    ));
    out
}

/// 用系统默认程序打开 URL。
///
/// TODO(v2): 底层 OS 命令调用已由 `platform::ShellPort` 端口包裹；旧调用点保留原实现
/// 以确保行为不变，新代码应走端口。
pub fn open_url(url: &str) -> Result<()> {
    open_target(url)
}

/// 用系统文件管理器打开目录。
pub fn open_folder(path: &Path) -> Result<()> {
    open_target(&path.to_string_lossy())
}

/// Windows 上「不分配控制台窗口」的进程创建标志。
///
/// 启动器是 GUI 进程：创建 `java.exe` / `cmd.exe` 这类控制台程序时，
/// 系统会为每个子进程新建一个控制台窗口。Java 检测会并发扫描几十个候选路径，
/// 用户看到的就是一片黑窗连续闪烁。加上这个标志后子进程照常运行、
/// 输出仍然走管道，只是不分配控制台窗口。
#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 让同步子进程不弹控制台窗口（非 Windows 平台无操作）。
///
/// 注意 `creation_flags` 是**覆盖式**设置：调用方若还要设优先级等其他标志，
/// 必须把标志先位或到一起再调一次，否则后设的会把这里设的顶掉。
pub fn hide_console(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// 让 tokio 子进程不弹控制台窗口（非 Windows 平台无操作）。
///
/// 与 [`hide_console`] 同一语义，针对 `tokio::process::Command`。
pub fn hide_console_tokio(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

fn open_target(target: &str) -> Result<()> {
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", "", target]);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(target);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(target);
        c
    };

    // `cmd /C start` 会先闪一个黑窗再弹出资源管理器，一并隐藏
    hide_console(&mut cmd);
    cmd.spawn().with_context(|| format!("打开失败：{target}"))?;
    Ok(())
}

/// 把文本写进系统剪贴板（尽力而为，失败只记日志）。
pub fn copy_to_clipboard(text: &str) {
    #[cfg(target_os = "windows")]
    {
        use std::io::Write as _;
        let mut cmd = std::process::Command::new("cmd");
        cmd.args(["/C", "clip"]).stdin(std::process::Stdio::piped());
        // `cmd` 是控制台程序：不隐藏的话每次复制都会闪一下黑窗
        hide_console(&mut cmd);
        if let Ok(mut child) = cmd.spawn() {
            if let Some(stdin) = child.stdin.as_mut() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
            return;
        }
    }
    #[cfg(target_os = "macos")]
    {
        use std::io::Write as _;
        if let Ok(mut child) = std::process::Command::new("pbcopy")
            .stdin(std::process::Stdio::piped())
            .spawn()
        {
            if let Some(stdin) = child.stdin.as_mut() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
            return;
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::io::Write as _;
        for tool in [
            ["wl-copy", ""],
            ["xclip", "-selection"],
            ["xsel", "--clipboard"],
        ] {
            let mut cmd = std::process::Command::new(tool[0]);
            if !tool[1].is_empty() {
                cmd.arg(tool[1]);
            }
            if let Ok(mut child) = cmd.stdin(std::process::Stdio::piped()).spawn() {
                if let Some(stdin) = child.stdin.as_mut() {
                    let _ = stdin.write_all(text.as_bytes());
                }
                let _ = child.wait();
                return;
            }
        }
    }
    log::warn!("未能写入剪贴板");
}

#[cfg(test)]
mod tests {
    #[test]
    fn file_url_decodes_spaces_and_cjk() {
        let dir = std::env::temp_dir().join(format!("bcl-fileurl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("我的 mod.jar");
        std::fs::write(&file, b"x").unwrap();
        // 标准 file URL 一律用正斜杠：Windows 是 file:///C:/...，POSIX 是 file:///tmp/...
        let encoded = format!(
            "file:///{}/%E6%88%91%E7%9A%84%20mod.jar",
            dir.to_string_lossy()
                .replace('\\', "/")
                .trim_start_matches('/')
        );
        assert_eq!(file_url_to_path(&encoded), Some(file));
        assert_eq!(file_url_to_path("not-a-url"), None);
        assert_eq!(file_url_to_path("file:///no/such/file"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;

    #[test]
    fn formats_bytes() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(1024 * 1024 * 3), "3.0 MB");
    }

    #[test]
    fn formats_duration() {
        assert_eq!(format_duration(Duration::from_secs(83)), "1:23");
        assert_eq!(format_duration(Duration::from_secs(3723)), "1:02:03");
    }

    #[test]
    fn similarity_ranks_exact_first() {
        assert_eq!(similarity("abc", "abc"), 1.0);
        assert!(similarity("abcdef", "abc") > 0.9);
        assert!(similarity("xxabcxx", "abc") > 0.7);
        assert_eq!(similarity("xyz", "abc"), 0.0);
    }

    #[test]
    fn fuzzy_filter_orders_by_score() {
        let items = vec!["Sodium", "Sodium Extra", "Iris", "Lithium"];
        let result = fuzzy_filter(&items, "sod", |s| s, 0.1);
        assert_eq!(*result[0], "Sodium");
        assert!(result.len() >= 2);
    }

    #[test]
    fn sha1_matches_known_value() {
        assert_eq!(
            sha1_bytes(b"abc"),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
    }
}

#[cfg(test)]
mod atomic_tests {
    use super::*;

    #[test]
    fn concurrent_atomic_writes_do_not_corrupt() {
        let dir = std::env::temp_dir().join(format!("bcl-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("c.json");

        let mut handles = Vec::new();
        for i in 0..8 {
            let p = target.clone();
            handles.push(std::thread::spawn(move || {
                for _ in 0..20 {
                    write_atomic(&p, format!(r#"{{"n":{i}}}"#)).unwrap();
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }

        // 最终内容必须是完整 JSON（不是两次写入的交错产物）
        let text = std::fs::read_to_string(&target).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).expect("内容应是合法 JSON");
        assert!(v["n"].is_number(), "{text}");

        // 不应残留任何临时文件
        let leftovers: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .filter(|n| n.contains("bcltmp"))
            .collect();
        assert!(leftovers.is_empty(), "残留临时文件：{leftovers:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
